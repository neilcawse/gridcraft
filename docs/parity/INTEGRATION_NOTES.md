# GridCraft Excel-parity integration

Base: Neil's `origin/integrated` at `2e8dc12384775b61675a918863c79a632773e9cc`.

| PR | Original squash | Integration commit |
| --- | --- | --- |
| X01 | `9127227d` | `ad7dc33a2c98c1b420ef3652ba6b99a68e1d6e4e` |
| X02 | `0aa0af00` | `573837efb50773cef1246598613884d5ba97aad2` |
| X06 | `2237e688` | `e48e070f4b73eabb2dc15c28f119b05641b3ed4e` |
| X08 | `d60d2996` | `16628e184833de00f1bae7c6e17927e18a1080ce` |

## X01 — XLSX pass-through and rich metadata

- `crates/xlsx/src/{read,sheet_read,sheet_write,write}.rs`: the base used typed `craft-xlsx` cells and parts; X01 added phonetics, rich errors and value metadata, custom views and properties, and ordered external links. Port those features to the typed path so x14 formatting, slicers, pivots, external caches, spill and Python formulas, and VML note ordering continue to use the base codec.
- `crates/xlsx/src/{package,passthrough}.rs`: retain typed OPC relationship resolution with the PR's deny-list. For reads through GridCraft's `ZipParts`, declared-empty ZIP members need no inflater; successful reads must match the declared size and charge decoded bytes. ZIP failures, including size mismatches, spend the attempted read allowance, capped at the remaining package budget. Once that budget is gone, non-empty parts are rejected before inflation. Keep table-child bindings for unmodelled sidecars without duplicating model-owned relationships and parts.
- `crates/xlsx/src/read.rs`: retain the incremental sheet-name allocator and Excel's acceptance of spaces-only names.
- Release the source shared strings and per-index phonetics immediately after worksheet import unless a retained macro sheet needs them. Chart and dialog capture do not read shared-string indexes; macro capture resolves its indexes before releasing the tables.

### Original X01 limitation: typed worksheet ZIP reads

The XLSX worksheet path changed in the [re-sync](#bounded-worksheet-zip-recovery) below. This describes the original X01 integration.

GridCraft's `ZipParts` check does not cover the separate `craft-xlsx` package reader at `a20dfd16`. In XLSX that reader opens root relationships and reads worksheet XML and its relationships, tables, comments and note VML. XLSB detection and import also use the dependency reader, including for workbook metadata, worksheets and table indexing. The parser streams rows from a fully decoded byte buffer, not directly from the ZIP decoder. The bounded ODS mimetype probe is separate and is not a worksheet extraction path.

`craft_zip::Archive::read` uses `craft_zip::preflight::read_entry`. It rejects decoder errors and output exceeding the directory declaration, but accepts a short successful decode, including zero output. `craft_opc::LazyPackage` charges decoded bytes, not compressed input: a successful empty decode costs zero, while a decoder error exhausts its separate budget. A short worksheet can reach the model without a ZIP diagnostic. The typed reader does not memoize part reads, so reads per import are bounded by sheet and table limits rather than unique parts.

The shared reader in `craft-libs` should skip the decoder for declared-empty entries, treat a short non-empty decode as a ZIP error, and charge it the failed-read allowance. GridCraft and the typed reader should use the same checked part reader and budget. Rejecting or memoizing reads of aliased or overlapping members is a low-cost partial mitigation for repeated reads, not a substitute for validating the decoded size.

## X02 — ODS/FODS imports

- `crates/xlsx/src/{ods,package}.rs`: the base's data-only adapter cannot carry X02 formulas, names, styles, or FODS. Use one rich parser, retaining exact bounded compressed mimetype detection, ZIP entry preflight, XML namespace bounds, and the decompression limits. Share a ZIP index between detection and bounded ODS reads without opening a typed XLSX package for ODS.
- `crates/xlsx/src/{ods,import_rules}.rs` and ODS tests: use the incremental sheet-name allocator with the incoming apostrophe cleanup and `History` reservation. Ignore foreign-namespace tables, clip rows and columns beyond the Excel grid with a warning, enforce in-grid expansion limits, and use typed cached errors. Retain malformed-package and resource-limit regressions as well as format and formula fixtures. The typed XLSB reader stays in place; the X02 ODS name-repair helper is not shared by that reader in this integration.
- `crates/engine/src/cmd/insert.rs`: retain the base's split command layout and expanded invalid-table-name test; both commands call the shared `gridcraft_core::valid_table_name`.

## X06 — Calculation locale

- `crates/core/src/value.rs`: add X06's printable ASCII weights to both the base's ASCII fast path and its Unicode primary/final collation passes; retain Arabic marks and digit-script weights at the secondary level. Keep one copy of the shared numeric-boundary tests, plus the incoming unique assertions. Localize numeric coercion at the text boundary, keeping formula literals invariant.
- `crates/numfmt/src/{lib,decimal,render}.rs`: separate width-bounded cell General from full export General and worksheet `TEXT` General. Keep the base's shared rendering and displayed-precision calculation; `crates/engine/src/io.rs` now uses the existing constant-rounding sweep when ODS requests precision as shown, so constants and formula results share rounding rules.

## X08 — Producer-specific workbook audit

- `apps/gridcraft-cli/src/check.rs`: layer producer classification, volatile-value pinning, and locale retries on the in-place oracle and compact round-trip snapshot. Keep the pivot indexer for `GETPIVOTDATA` and the directory walk's inode/depth handling while expanding directory scans to all six supported workbook extensions.
- `apps/gridcraft-cli/src/check/{fidelity,package,rels}.rs`: retain one bounded, owner-aware relationship comparison. The calculation chain is the only unconditional kind exemption. Missing pivot cache records are excused only for a surviving saved cache owner whose definitions explicitly request refresh on load. Owner filters and count checks still apply.
- `apps/gridcraft-cli/src/check/calc.rs`: trim cached error literals and recognize `#N/A!` as `#N/A`. Restore bare-literal matching for `Other` and `Unknown` producers, counting those matches in `errorDetailCache`; only Google Sheets can use the colon-delimited reason. Excel and other specifically identified producers still compare text as text, an intentional difference from the base's producer-independent grading.
- `crates/calc/src/{eval,recalc}.rs` and their child modules: add the legacy one-cell `SUMPRODUCT` reading to the existing evaluation host, retaining its active-cell, spill/table occupancy, and linked-workbook features. The alternate reading is for checking older Excel caches, not normal recalculation.
- `crates/xlsx/src/lib.rs`: implement the root-stream API for XLS producer metadata on the base's bounded `craft-cfb` reader; do not restore the deleted CFB parser. Retain the generated case-insensitive root-stream regression.

## X09 — XLSX package round-trip

X09b checks both definition identity and the range native refresh resolves. Save tries the original name, the bare name, then a sheet-qualified name before falling back to an explicit range. An unchanged cache can retain its snapshot even if its bound name now points to different cells; the next refresh uses the current definition. An unresolved imported name cannot silently acquire a source. External caches are kept only, never rebuilt from local cells.

Kept worksheet sources retain their bytes when the original attributes still bind correctly. Rebuilt local sources write only supported unqualified attributes. Cache IDs are assigned across kept and rebuilt caches; the x14 cache ID is written only when imported or needed by a slicer. Slicer targets are checked against the definitions that will be written before any slicer or cache parts are emitted.

Pivot slicer caches reuse an imported cache name only when the name is free or still belongs to that cache's original marker. A marker is owned only while no other workbook-scoped name or table shares its name; a sheet-scoped name of the same spelling does not take it away, but does keep a new cache from using a free name. Imported markers are written as ordinary defined names, retaining their attributes even if the cache is pruned; only caches without an existing marker synthesize a name. A copied sheet's slicers drop the import provenance, so the original keeps its cache name.

## X17 — XLSX table name collisions

X17 repairs table names on XLSX open and before save. A [table's `displayName`](https://learn.microsoft.com/en-us/dotnet/api/documentformat.openxml.spreadsheet.table?view=openxml-3.0.1#remarks) must be unique among table and defined names (ECMA-376 Part 1 §18.5.1.2). Defined names of either scope take precedence, including print areas and titles, kept definitions and hidden storage names. Otherwise the first valid table in sheet order, then table order, keeps its spelling. Each rename is reported with the sheet and old and new table names; reopening the repaired file does not repeat it.

GridCraft refuses a case-insensitive table name collision in Define Name and Name Manager rename. A name that already has a table's spelling (from an earlier GridCraft version, which allowed it) can still be edited or defined over; only a new spelling is refused. Create from Selection reports each colliding label as skipped, even when replacing defined names. Solver's fixed names and the stash's fixed chunk spellings are unchanged: the XLSX repair renames a colliding table rather than its hidden definition.

An ambiguous reference follows the first original table with that spelling. Unqualified references in a table's column formulas and in its data or totals cells can instead identify that table by its original name; header cells and overlapping tables do not establish a cell owner. A reference to no table that is spelled like a repaired name becomes the error it evaluates to (`#REF!` for a structured reference, `#NAME?` for a bare name), so it does not start naming that table on reopen. File table IDs identify table slicers; X09b's bound pivot definition identities are retained. Literal text (including chart series titles and `INDIRECT` arguments) is not rewritten as a table reference. Unparseable formula references are not inferred from text.

Save warnings reach the app's info bar on desktop path saves (including AutoSave), host saves, and Backstage exports, once the file is written or handed over: a failed host save shows only its error. The info bar uses the same summary as open; the engine's save result carries the complete warning list. A save without warnings leaves any existing notice alone. Save repairs the written package, not the live workbook, so saving the same malformed workbook again repeats its rename warnings. A save the user asks for always shows them; AutoSave shows them only when they differ from the warnings last shown for that open workbook at its path, so a dismissed notice stays dismissed. Saving to another path, closing or reopening starts afresh.

An in-workbook hyperlink target has at most one leading `#` marker: `#Data!A1` names `Data`, but `##Data!A1` names the distinct sheet `#Data`, with no fallback to `Data`. Instead of discarding extra markers, XLSX saves these sheet locations in Excel's quoted spelling (`'#Data'!A1`) and preserves opaque targets such as `##Something` without following them. Both `#NAME?` and `##NAME?` still canonicalize to the broken reference `#NAME?`.

A bare token in a workbook-scoped defined-name body can depend on the caller's sheet. If a sheet-local name shadows that token, X17 leaves it alone rather than forcing all callers onto the table; when the table is renamed because of that local name, the token no longer reaches the table from other sheets. Use an explicit structured reference to identify the table in a caller-independent way.

Kept package content GridCraft does not parse (connections and the data model, kept chart and macro sheets' own parts) is not rewritten; only kept sheets' defined names are.

Table slicers follow a repaired table on open and on save, and are written since X19.

See Microsoft's [table naming rules](https://support.microsoft.com/en-us/excel/rename-an-excel-table) and [structure reference grammar](https://learn.microsoft.com/en-us/openspecs/office_standards/ms-oe376/bcd72180-31a3-423b-8f83-d224b2286da3). A scan of conventional table parts found no collisions in 1,122 public table workbooks (33,370 eligible XLSX-family rows; 19 unreadable). A second scan of 2,125 public packages with table parts (307 of them with sheet-scoped names) found no table sharing a name with a defined name of either scope. The repair is tested with synthetic packages; how Excel repairs such malformed packages remains unmeasured.

## X21 — XLSX hyperlink kinds

XLSX hyperlink kind comes from file structure on open and the model's `external` flag on save. A resolved relationship with a target is external; a nonempty `location` on that relationship is kept after `#` (for example, `https://a.example/book.xlsx#Sheet1!A2`). A `location` alone is internal, including [a zero-length `location`](https://learn.microsoft.com/en-us/openspecs/office_standards/ms-oi29500/842e6c5e-cfaf-4d16-8395-a64547b5e22b). The model adds a `#` marker to scheme or network-path text that navigation would otherwise open externally or refuse: `location="http://a.example"` becomes `#http://a.example`, and `location="file:report.xlsx"` becomes `#file:report.xlsx`. This does not bypass navigation's validation or X17's handling of error tokens and doubled markers.

Only an external model link writes a relationship. Internal links write `location` using X17's rules. The first save can canonicalize the spelling without changing the destination (for example, `#'#Data'!A1` becomes `'#Data'!A1` and `##NAME?` becomes `#NAME?`); later cycles retain that spelling. Insert › Link still sorts new targets as before (`links_outside`), and `HYPERLINK()` formulas are unchanged.

Native workbook JSON with no `external` field uses the old export heuristic once on read: after trimming for the check only, `://` anywhere, a leading backslash UNC prefix, or a case-insensitive leading `mailto:` or `file:` means external. Explicit `true` and `false` always win. XLSX export itself never infers the kind from the target.

A scan of 49,655 public XLSX-family packages (24 unreadable) found 268,581 worksheet hyperlinks in 3,283 packages: no `location` contains `://`, no `location`-only link starts with a URL scheme or network path, and no hyperlink relationship target starts with `#`. The change is tested with synthetic packages; how Excel itself follows a `location` that reads like a URL remains unmeasured.

Known gap: OPC-Internal hyperlink relationships are read as external worksheet links, so the in-package destination and relationship-target fragment are not preserved. Scanning 33,370 public XLSX-family packages found 1,179 `/hyperlink` relationships without `TargetMode="External"` in 34 packages across all parts (23 packages could not be fully read). Of the worksheet `<hyperlink r:id>` references, zero in zero packages resolved to a relationship without `TargetMode="External"`, including zero with a target fragment (25 packages could not be fully read for this check).

## X19 — XLSX table slicers

Table slicers are written on save instead of being dropped. The package follows Excel's own files (public corpus: the 118-8 SpreadsheetBench workbooks) and [MS-XLSX §2.6.97 `CT_TableSlicerCache`](https://learn.microsoft.com/en-us/openspecs/office_standards/ms-xlsx/c3629be2-99fe-44b7-970c-3ea6df625cf5): a cache with `name`, `sourceName` (the written column header) and an extension `{2F2917AC-EB37-4324-AD4E-5DD8C200BD13}` with `x15:tableSlicerCache`. The workbook lists it in `x15:slicerCaches`, extension `{46BE6895-7355-4a93-B00E-2C351335B9C9}`. The sheet lists its table slicer part in `x14:slicerList`, extension `{3A4CF648-6AED-40f4-86FF-DC5316D8AED3}`. The drawing frame's compatibility choice requires `sle15`, and the cache has a workbook-scoped `#N/A` defined name. The selection is the table's AutoFilter. The cache uses the actual serialized table and column ids, recorded while writing the table.

Table and PivotTable slicers go through one planner, so X09's name-ownership rules apply to both: slicer names are unique across kinds, an imported cache keeps its name only while it is free or still owned by its original marker, and new caches are `Slicer_<column>`. An imported table cache also keeps its item options (`sortOrder`, `customListSort`, `crossFilter`), which the model doesn't edit; a copied sheet's slicers drop them with the rest of the import provenance.

Table slicers follow table and column renames, including X17's save-time table name repair. Removing a table or slicer column removes its slicers on every sheet in the same undoable edit. Saving defensively drops slicers whose source table is not written, has no data rows, or lacks the column, and reports a warning. Dropped slicers leave no cache, part, list entry or frame; an imported marker survives as an ordinary workbook name, as for pivot slicers. No new marker is generated for a dropped slicer.

Reading: one reader finds slicer parts and caches through their relationships, even if the workbook or worksheet listing is missing. After X17's repair a table slicer resolves by file table and column id. Within a resolved table, `sourceName` can recover a column id that is missing, dangling (no column of the table has it) or malformed. Without a table id, a header must match exactly one table; a dangling table id is not rebound to another table. Unresolved slicers and frames without slicer parts warn and are skipped. Table slicers retain their name, style, button height and cache provenance; captions are `ST_Xstring`-decoded and encoded for both kinds. OLAP slicers are still skipped with a warning.

Baseline failures: `cross_sheet_table_slicer_imports_without_skipped_object_warning` was this gap (the PivotTable reader warned about the table slicer's frame) and passes. `pivot_slicer_round_trips` and `pivot_slicer_keeps_every_connected_pivot_table` are not: they compare a PivotTable filter's selected list in order, and the fixture's custom Product item order (`C, A, B`, from `ce8f5fca`) reads the hidden items back as `["C", "A"]` for `["A", "C"]`. The selection is the same set; the fix belongs to the PivotTable reader or the test, not to slicers.

## X26 — Keep table totals visible during filtering

Excel-saved public SpreadsheetBench examples `31202/1_31202_input.xlsx` and `49939/1_49939_input.xlsx` have table refs `A1:J48` and `A19:H28`, but AutoFilter refs `A1:J47` and `A19:H27`; both have `totalsRowCount="1"` and a visible totals row. [ECMA-376 Part 1](https://ecma-international.org/wp-content/uploads/ECMA-376-1_5th_edition_december_2016.zip), §§18.3.1.2 and 18.5.1.2, describes the filter ref and the table's totals count; it does not require a totals-free filter ref. In fact, the informative Annex L.2.4.6 shows a full-table filter ref without criteria. The writer follows the observed Excel save convention.

Native table filters evaluate data rows only. A worksheet filter counts as a table proxy when it matches the table header, column bounds, and either the last data row or the full table's end. The full-table proxy also excludes totals from dropdown items, Top/Bottom and Above/Below Average samples, and the classification of filter-hidden rows. Turning the totals row on or off moves a full-table proxy with the table, so it never strands on the removed totals row or loses its criteria on save. Wider and partial worksheet filters keep their original evaluation ranges; existing XLSX overlap serialization restrictions still apply. Slicers edit native table criteria, taking over an exact worksheet proxy if present; other filters remain distinct. If separate active ranges cover the same row, either can hide it. These coexistence and proxy rules are GridCraft choices, not measured Excel behavior.

The model stores the worksheet filter's range and criteria, not whether it came from the table dropdown or was created by hand. An exact match on a headered table follows the table; this preserves its data scope and criteria across the toggle and save. An exact match on a headerless table is not a proxy and does not move.

Known gaps for a later measured lane: Excel's Data > Clear targets the filter around the active cell; GridCraft clears criteria from the worksheet filter and every native table filter on the sheet, and does not sync slicer selections on Clear.

XLSX has one row hidden flag without hide provenance. On import, an active native or worksheet filter whose ref exactly equals its full table's range is treated as stale: the totals-row flag is cleared but the data-row flags are kept. A correctly bounded or inactive filter does not clear a hidden totals row. This recovery policy is not measured Excel behavior and may reveal a manually hidden totals row in the stale active case. Likewise, an older file saved with an already-correct filter ref but a hidden totals row cannot be repaired safely; the hidden flag is preserved as manual visibility.
No recovery is attempted for the correctly bounded legacy case, even when a slicer cache records a selection: that cache does not distinguish a filter-hidden totals row from a manually hidden one.

## X27 — Table names and sheet-scoped defined names

A table's name must be unique among table and defined names of any scope (ECMA-376 Part 1 §18.5.1.2), regardless of case ([Microsoft: rename an Excel table](https://support.microsoft.com/en-us/office/rename-an-excel-table-fbf49a4f-82a3-43eb-8ba2-44d21233b114)). Table Name checked other tables and `Workbook::names`, which holds workbook names and names scoped to worksheets. It missed names scoped to kept chart, dialog and macro sheets, which live only in `PreservedSheet::names`. A table could therefore be renamed to such a name, and X17 then renamed it on save without being asked. Insert Table's own `Table<n>` and Forecast Sheet's checked tables only.

One check, `Workbook::table_name_taken(name, except)`, now decides for every editing command that gives a table a name. Names given by the user are refused with "The name entered already exists. Enter a unique name."; generated names come from `Workbook::next_table_name`, the first free `Table<n>`.

| Entry point | Before | Now |
| --- | --- | --- |
| `table.rename` | tables, `wb.names` | shared check; the renamed table keeps its own name in another case |
| `insert.table`, `home.formatAsTable` with `name` | tables, `wb.names` | shared check |
| `insert.table`, `home.formatAsTable` without `name`, `data.fromTextCsv` | `Table<n>` free among tables | `next_table_name` |
| `data.forecastSheet` | `Table<n>` free among tables | `next_table_name` |
| `sheet.move` with `copy` | the copy's tables are dropped at this base, so no name is given | unchanged by X27 itself. The integrated `copied_table_names` allocator uses `table_name_taken`, including kept-sheet definitions and marker-less slicer-cache names found by X23's review |
| Paste, duplicate | no path creates a table | unchanged |
| XLSX import and save repair | X17 already counts kept sheets' names | reads the stored name instead of re-parsing attributes, and assigns the first free `Table<n>` instead of preserving or suffixing a reserved prefix; XLSB, ODS and CSV import create no tables |

A name is taken by:

- another table: spec-derived (§18.5.1.2);
- a defined name of any scope, including those of kept sheets: spec-derived (§18.5.1.2);
- an imported slicer cache's name (`Slicer::imported_cache`): GridCraft's rule, from X09/X19. Save keeps that name and writes it as a workbook `#N/A` name when the file had no marker for it, so the name shares the defined-name scope. A marker read from the file is already in `Workbook::names`;
- a name starting `_xlnm.`, in any case: spec-derived. ECMA-376 Part 1 §18.2.5 reserves the prefix for built-in names ("End users shall not use this string for custom names in the user interface"). Whether Excel refuses such a table name, and with which message, is unmeasured;
- a name starting `_xlchart.`: GridCraft's rule. The XLSX writer makes these names for Excel 2016 charts at save time, and the reader takes them back as chart data, so they never reach `Workbook::names`. Excel's behaviour is unmeasured.

X17's repair and the editing commands use the same reserved-prefix check. Cache priority is intentionally different at the XLSX boundary: if an imported table and a cache without its own defined-name marker conflict, keep the table spelling, which formulas may reference, and let the writer choose a different cache name. In an edit the user is choosing a new table name, so the existing cache name is taken.

Names compare with `gridcraft_formula::same_name`: ASCII case-insensitive like `Workbook::table`, plus the Unicode case fold already used by Define Name's table check and by X17's repair. Without it, a `GRÖSSE` table beside a `Größe` name would still be renamed on save. How Excel folds non-ASCII table names is unmeasured. `same_name` now compares folded characters lazily, so the check allocates nothing.

To be read without parsing XML on every keystroke, a kept sheet's defined name now holds its unescaped `name` apart from its other attributes (`PreservedName::name`). Its element is written with the same bytes as before: `localSheetId`, then `name`, then the other attributes. A kept `definedName` without its required `name` is dropped on read, as a workbook name is.

Unmeasured, for the lead to measure in Excel: the message for a taken name (the text is the base's, unmeasured in this lane), the behaviour for `_xlnm.` and `_xlchart.` table names, whether Excel's own `Table<n>` skips a number a sheet-scoped defined name or a differently cased name holds, and Excel's case fold beyond ASCII.

Tests: `crates/engine/src/tests/table_name_scopes.rs` covers every entry point against a synthetic package whose dialog sheet holds sheet-scoped names. It includes case-insensitive, reserved, slicer-cache and non-ASCII cases, and a guard showing that a free name works and the kept names are written back unchanged.

## X25 — Whole-row and whole-column paste

- [Microsoft's move/copy guidance](https://support.microsoft.com/en-us/excel/move-or-copy-cells-rows-and-columns) describes transferring full lines, including their cell formats and hidden cells. [Paste options](https://support.microsoft.com/en-us/excel/paste-options) distinguishes ordinary paste from explicit column-width options. The documentation does not settle how Copy or Cut affects line sizes or inherited line formatting.

The following results were measured in Excel for Mac 16.115.2 using synthetic action probes.
`Range.Copy Destination:=...` and `Range.Cut Destination:=...` were used to isolate worksheet
effects from clipboard effects. All the returned `Formula` strings were literals or blank, not
formulas. The observed styles of sampled populated cells moved with those cells.

| Synthetic action probe | Observed worksheet effect | Excel extent after (UsedRange / Last Cell) |
|---|---|---|
| `x25-copy-rows-to-t-a8`, `x25-copy-rows-to-t-8-9`, `x25-copy-rows-explicit-to-t-a8`, `x25-copy-rows-explicit-to-t-8-9` | Both destination heights become zero; the first row takes the source's fill and bold, the second loses the old fill. Source unchanged. | Destination `A1:I10` / `H10` |
| `x25-copy-cols-to-t-h1`, `x25-copy-cols-to-t-h-i`, `x25-copy-cols-explicit-to-t-h1`, `x25-copy-cols-explicit-to-t-h-i` | Both destination widths become zero; sampled cells take the copied cell styles. Source unchanged. | Destination `A1:J9` / `J8` |
| `x25-copy-blank-column-style` | An empty styled source column changes the destination column and its blank cells from yellow/italic to blue/bold. Width is unchanged. | Not sampled |
| `x25-cut-rows-to-s-a8`, `x25-cut-rows-to-t-a8` | Same destination effect as row copy. Source lines return to default height, lose visible row formatting and no longer contain the moved values. | Destination `A1:I10` / `H10` |
| `x25-cut-cols-to-s-h1`, `x25-cut-cols-to-t-h1` | Same destination geometry as column copy. Blank destination cells inherit the source blue/bold style. Source widths and blank-cell styles reset, and the moved values are gone. | Destination `A1:J9` / `J8` |
| `x25-default-row-over-custom`, `x25-default-col-over-custom` | A default source resets the destination size, and the destination row loses its prior fill. In the column case only one stored destination cell was sampled; it is cleared and reads Normal. | Destination unchanged: `A1:I9` / `H8` |
| `x25-bare-row-over-untouched`, `x25-absent-row-over-untouched` | Both empty copies leave destination geometry and formatting unchanged. Bare versus absent row has no measured effect other than the different destination address. | Destination `A1:I11` / `H11` and `A1:I12` / `H12`, respectively |
| `x25-control-a3-b4` | An ordinary rectangle changes cell formatting and content, not line sizes. The aggregate row style readback becomes mixed, which does not establish loss of inherited formatting on untouched cells. | Destination unchanged: `A1:I9` / `H8` |
| `x25-used-base`, `x25-used-bare-row`, `x25-used-width-col` | Bare row and width-only column do not extend this data rectangle. | `C3:E5` / `E5` |
| `x25-used-height-row`, `x25-used-style-row` | Height-only and styled rows extend the reported row bound. | `C3:E40` / `E40` |
| `x25-used-style-col` | A styled column extends the reported column bound. | `C3:J5` / `J5` |

For the action cases the baseline Excel extent is `A1:I9` / `H8`; a sheet not receiving the paste
retains that extent. Last Cell need not be UsedRange's bottom-right, including with hidden lines
in these workbooks. Since X33, inspection reports Excel's UsedRange and navigation uses its Last
Cell, while print, export and calculation keep the shared work extent; see
[X33](#x33--reported-usedrange-and-last-cell).

GridCraft transfers size and effective visibility for contiguous whole-line `edit.paste`, and
transfers inherited row and column styles. An absent source resets those fields. For a default
source column, that destination style reset is inferred: Excel showed the style reset on blank
cells in the vacated Cut source, but the default-column Copy did not measure a blank destination
cell or the destination column's aggregate style. Same-workbook Cut resets the transferred
fields on the source and moves them as they stand at paste time. If the original source sheet
is no longer at the recorded index, GridCraft refuses the paste rather than clearing another
sheet. Full-size explicit ranges and line syntax are equivalent. Line and cell edits share one
undo entry and line changes respect the sheet's formatting permissions.

As of X31, a protected sheet's formatting permission does not let a whole-line paste or cut
change inherited Locked or formula-Hidden flags, including on blank cells. A refused transfer
leaves the workbook unchanged. This guard compares final effective protection, including where
a cell's explicit style masks a line style; it does not change protection on other paste paths.

Zero size demonstrates effective geometry. These probes did not save XML; their Batch 5 re-runs
did return `Hidden`, `OutlineLevel` and `ShowDetail`, and since
[X44](#x44--whole-line-paste-carries-outline-levels) the outline level and collapsed-summary
marker transfer with the line. Thickness and bare markers stay on their existing lines. The
system clipboard, drag-and-drop, filtered and packed copies, and tiled pastes remain unmeasured
and retain their previous behavior. See X32 for Paste Special All and Insert Copied Cells.

## X29 — Cut source sheet identity

A pending Cut records its source sheet by position. Inserting a sheet before it, deleting it or
moving it can leave another sheet at that position. Paste, Insert Cut Cells and the whole-line
paste of X25 now compare the sheet there with the one that was cut. If they differ, the command
is refused before anything changes, and the cut stays pending; cutting again works. Sheets
added after the source, and renames, leave the cut valid. After a rename, references to the moved
cells follow them under the sheet's new name.

Whether Excel cancels cut mode when a sheet is inserted, deleted, moved or renamed is unmeasured.
Refusing is the conservative choice; it never moves cells from a sheet the person did not cut.
Copy is unaffected, because it pastes from the snapshot taken when copying. Drag-and-drop cuts and
pastes in one step, so no sheet change can come between them.

Enter-to-Paste shows the refusal without dismissing it on the same keystroke and leaves the
clipboard pending, like Cmd+V and the ribbon. It still ends copy mode after a successful paste.
Excel's behavior on refusal is unmeasured; this keeps GridCraft's own paste paths consistent.

## X31 — Whole-row AutoFill carries row formatting

Measured in Excel for Mac 16.115.2 on a synthetic workbook using
`Range("3:4").AutoFill Range("3:9")` with the default fill type, not a fill-handle drag. Sheet
`S` stores rows 3, 4 and 8 with a row style, `customFormat` and a custom height: red bold 30 pt,
blue bold 38 pt and green 22 pt. Column A holds 1, 2 and 6 and column B holds `=A<n>*2`.

| Readback | Rows 5–9 after the fill |
|---|---|
| Height (`RowHeight`, pt) | 30, 38, 30, 38, 30: the source rows in turn |
| Row style, fill, bold | GC Red Bold, GC Blue Bold, GC Red Bold, GC Blue Bold, GC Red Bold; row 8 loses its green |
| Cells A and B | A continues the series 3–7 (row 8's stored 6 is replaced by the series value, also 6); B holds `=A5*2` … `=A9*2` with values 6–14; each cell takes its source row's style |
| Rows 2, 3, 4, 10 | Unchanged |
| `Hidden`, `OutlineLevel`, `ShowDetail` | Not returned by Excel (unmeasured) |

The probe did not read UsedRange or Last Cell for this case, did not save the workbook (so no
`customHeight`/`customFormat` XML), and sampled only columns A and B.

GridCraft `edit.autoFill` now gives each line the target adds to an entire-row source the height,
custom-height flag, saved size and row style of the source row it lines up with, counting in
source-sized steps from the source's first row. It reuses X25's `LineAxis::replace`, so line
and cell edits share one undo entry. Destination outline/collapse, thickness and bare-row
markers stay on their own lines. Since [X64](#x64--whole-row-autofill-carries-row-visibility)
visibility follows the source row too, except on filter-hidden destination rows.

Inferred, not measured:

- **Hidden** was not measured here. X31 kept destination visibility; X64 measured it and
  replaced that rule.
- **A source row with no record** resets the target row to the default height and no row style,
  as in X25 paste; both measured source rows had a record.
- **Protected sheets** need row-formatting (or column-formatting) permission for line changes.
  That permission cannot change inherited Locked or formula-Hidden flags; neither can clearing
  a cell format expose such a change. Existing protection rules for explicit cell-style writes
  otherwise remain unchanged.
- **Upward fills** (target above the source) line rows up as the cell fill does: the row just
  above the source takes its last row.
- **Non-default fill modes.** Copy, Formats, Series, Alternate, Extend and the date modes repeat line
  formatting. Formats leaves content alone: populated cells paired with an absent source cell
  take its effective format. Fill Without Formatting (`values`) does not transfer line formats;
  new content in an empty cell takes the destination's effective format. The existing AutoFit
  pass may recompute automatic heights after a small fill; custom heights are not recomputed.
- **Whole columns** are handled symmetrically: width, saved width flags and column style
  repeat across the target. Whole-column AutoFill was not measured. Its reach is
  limited, as before, by the 5,000,000-cell fill cap (at most four 1,048,576-row columns).

Partial-range AutoFill (any source that is not entire rows or entire columns) and Fill
Down/Right/Up/Left keep their previous behaviour and leave line formatting alone.

## X64 — Whole-row AutoFill carries row visibility

Evidence: Excel for Mac 16.115.2, object-model measurement of a synthetic workbook. The X31
fixture uses `Range("3:4").AutoFill Range("3:9")` (default fill type), with source row 4 hidden,
destination row 8 hidden beforehand, or both. Row 8 starts with -81 and -82 in all three cases.

| Case | Rows 5–9 `Hidden` after the fill | Rows 5–9 `RowHeight` (pt) |
|---|---|---|
| Source row 4 hidden | F, T, F, T, F | 30, 0, 30, 0, 30 |
| Destination row 8 hidden | F, F, F, F, F (row 8 shown again) | 30, 38, 30, 38, 30 |
| Both hidden | F, T, F, T, F (row 8 stays hidden) | 30, 0, 30, 0, 30 |

Each destination row takes the Hidden flag and height of the source pattern row it lines up
with, repeating the pattern; source rows 3 and 4 keep theirs. Values, formulas and styles fill
exactly as in X31 (A8 equals 6; B8 is `=A8*2` and equals 12). Every row read `OutlineLevel` 1
and `ShowDetail` true before and after, so these cases do not distinguish moving the outline
from keeping it.

Old rule (X31 decision 1, unmeasured): AutoFill keeps each destination row's Hidden flag. New
rule: whole-line `edit.autoFill` transfers visibility with height, custom-height flag, saved
size and line style, through the same `LineAxis::replace` as whole-line Paste.
Rows that GridCraft treats as hidden by an active sheet or table filter keep their visibility.

Unmeasured, unchanged: the outline level and collapsed-summary marker stay on the destination
line, and AutoFill adds no collapsed summary. Whole-line Paste, Paste Special All and Insert
Copied Cells are unchanged: they already move visibility, outline and marker.

Inferred, not measured:

- **Stored height of a hidden row.** Excel reads a hidden row's `RowHeight` as 0; GridCraft
  keeps the source row's stored height under the Hidden flag (38 pt here), as Paste does.
- **Fill modes.** The modes that repeat line formatting (see X31) also repeat visibility; Fill
  Without Formatting transfers neither. Only the default fill type was measured.
- **Whole columns** take the source column's Hidden flag symmetrically.
- **Filtered destination rows** keep their previous visibility under GridCraft's existing
  rule: a hidden row in the data span of an active sheet or table filter counts as filtered,
  even if it was hidden by hand (GridCraft does not record why a row is hidden; Clear uses the
  same rule). The fill still changes the row's cells and other line formatting as before.
- **Upward fills** repeat visibility using X31's pattern alignment. A missing source line
  resets the destination to default size and visibility, except that filter-hidden destination
  rows stay hidden.

## X32 — Paste Special All and Insert Copied Cells carry line formatting

**Measured (`x25-paste-special-all-rows`, `x25-insert-copied-rows`):** In Excel for Mac 16.115.2,
copying `S!3:4` then using Paste Special All or Insert Copied Cells at `S!A8` gave rows 8 and 9
an effective height of 0 pt. Row 8 took row 3's red, bold style; cell A9 took A4's Normal style.
A3–A5 were unchanged and A8/A9 took A3/A4's values. With Insert, the old A8/A9 and their row
formats moved to rows 10/11 (12 pt green and 0 pt yellow); with Paste Special All, A10/A11 stayed blank.

GridCraft's internal Paste Special All now shares the ordinary whole-line Paste path. It copies
the line style, size (including saved size and custom-height flag) and visibility. The shared
protection guard also applies. Insert Copied Cells uses Paste Special All after shifting the
existing lines; one undo or redo restores both cell and line changes. The rules for reporting
UsedRange and Last Cell are unchanged by this lane.

**Inferred or unmeasured:** Column C's whole-column Bold readback changed from `false` to `true`
after Paste Special All; GridCraft tests C8/C9's inherited bold as an inference, not as a sampled
Excel result. The whole-column readback stayed `false` after Insert. Batch 4 returned no hidden,
outline or named style for row 9, and no XML was saved. GridCraft follows ordinary Paste:
visibility transfers and an unstyled source line clears the destination's line style. Boundary
edges and bare-row markers stay on their own lines. X44 also transfers outline levels and
collapsed-summary markers; Batch 5 observed the new summary marker after Paste Special All,
but not after Insert Copied Rows. Whole columns use the same rule as rows; the clipboard
probes only exercised rows. Undo/redo, Insert Cut Cells and the system clipboard were not compared.
Insert Copied and Insert Cut Cells check row/column formatting protection against the sheet as
the insertion left it, so a new line that inherited the format of the line before it and is
then given a different source format counts as a formatting change. In Batch 5's protected
Insert Copied Rows probe (Insert Rows allowed, Format Rows denied), Excel returned `Parameter
error.` and left A8/A9 and rows 7–10 unchanged. That is consistent with a refusal, but the error
text does not name protection and the probe did not isolate which change caused it.

Other Paste Special modes (including Values, Formulas, Formats and All Except Borders), arithmetic
operations, Skip Blanks, Transpose, Paste Link and partial-range paste retain their previous
behavior. Drag-and-drop and filtered, packed, tiled or full-sheet sources do not transfer line
formats via this change.

## X33 — Reported UsedRange and Last Cell

Evidence: the `used_range` and `last_cell` object-model readbacks of every X25 case in the three
default-cohort run sets and the X25-clipboard run (Excel for Mac 16.115.2); all four agree. They
are `UsedRange` and `SpecialCells(xlCellTypeLastCell)` readbacks, not Ctrl+End keypresses.

| Final state | UsedRange / Last Cell |
|---|---|
| Fixture S and T before any action: cells to A1:I9, row 9 and column I hidden | `A1:I9` / `H8` |
| Data `C3:E5` alone, plus a bare `<row r="40"/>`, plus a width-only column J | `C3:E5` / `E5` |
| Data `C3:E5` plus a height-only or a style-only row 40 | `C3:E40` / `E40` |
| Data `C3:E5` plus a style-only column J at the default width | `C3:J5` / `J5` |
| Whole rows 3:4 copied, cut or Paste Special All to row 8 (rows 8:9 hidden) | `A1:I10` / `H10` |
| Whole columns C:D copied or cut to column H (H:I hidden) | `A1:J9` / `J8` |
| Insert Copied Cells at row 8 (old row 9, hidden, now row 11) | `A1:I11` / `H10` |
| A3:B4 copied to A8; default row/column copied over custom row 8 / column H | `A1:I9` / `H8` |
| Bare or absent row copied over untouched row 11 / 12 | `A1:I11` / `H11`, `A1:I12` / `H12` |

**UsedRange rule** (`Sheet::reported_used_range`). The shared extent (stored cells, styled
blanks included, and spills) grown along each axis by the line records Excel counts.

- Measured: a row height or row style counts; a column style counts; a column width alone and a
  bare row element do not. A row record grows only the row bounds (`C3:E40`, not `A3:E40` or a
  full-width range), and a column record only the column bounds.
- Inferred: a saved row height also counts when it does not override the default geometry
  (`ht` without `customHeight`). A visibility-only row counts and a visibility-only column does
  not, following the measured difference between a row height and a column width. This does not
  override a column style: a hidden styled column still counts in UsedRange. Visibility alone
  was not isolated in a probe. An outline level or a collapsed mark counts on either axis. After
  a pasted hidden group, Excel's extent includes the next line (row 10, column J), and Batch 5
  read `ShowDetail` false there; X44 sets the collapsed mark on that line, which reproduces the
  extent. Whether the mark is what Excel counts stays inferred. A line above or left of the
  cells extends the top or left bound too. With no cells and lines on only one axis, the other
  axis spans its first line. Thick-edge flags do not count.
- `saved_element` (a bare `<row>` kept for save and custom-default fitting) does not count, per
  `x25-used-bare-row`. The sizing probe that saw a trailing bare row in UsedRange used a switched
  custom-default sheet, where that row fits to a non-default height; GridCraft gives the fitted
  row a size, so it counts there by the height rule.

**Last Cell rule** (`Sheet::last_cell`). The bottom-right corner of the reported extent, stepped
back over its trailing rows and columns of zero effective size. Measured: hidden trailing row 9,
11 and column I are skipped (`H8`, `J8`, `H10`); a trailing row without a style or cells is not
(`H10` after row paste). Inferred: non-hidden zero-size lines and filtered rows are skipped like
manually hidden ones; an entirely hidden axis keeps its first reported line; an empty sheet gives A1.

**Consumers switched.** `document.inspect` `usedRange` (and so CLI `info`) reports the new
extent. `edit.goToSpecial` `lastCell`, Ctrl+End and Ctrl+Shift+End in the grid, and
`review.workbookStatistics` `endOfSheet` use the same Last Cell rule. The end-of-sheet field moved because
[Microsoft documents it as "End of sheet / Last cell"](https://support.microsoft.com/en-us/excel/check-workbook-statistics);
it is still `null` on an empty sheet. Every other `Sheet::used_range` caller is unchanged,
including print/PDF, CSV and other exports, calculation, charts, pivots, Ctrl+arrow target
calculation, Go To Special's search scope, `sheet.read` and the scrollbar extent. This changes published
command output: `document.inspect` and `review.workbookStatistics` can report a larger range or a
different end cell than before.

In the normal grid view, a small viewport may need to scroll beyond the legacy physical scroll
cap to show a selected endpoint near the last worksheet row or column. The view now allows the
offset needed to show that endpoint while it remains selected, without changing the shared
used-range scrollbar bounds. This also fixes the pre-existing snapback after Ctrl+arrow to a
physical sheet edge. On base `c40a8d51`, a 600×420 keyboard test reached `XFD1048576` with
Ctrl+Down and Ctrl+Right but failed the visibility assertion after three more frames. The
regression also checks Ctrl+End and Ctrl+Shift+End with formatting-only bounds. From such a
revealed offset the vertical scrollbar can still move up, but a further wheel, drag or click
down over it no longer snaps the view back to the legacy limit.

**Residual differences** (paste payload, documented in `docs/gaps.md` §25). The outline residual
is resolved by [X44](#x44--whole-line-paste-carries-outline-levels): whole-row/column Copy, Cut,
Paste Special All and Insert Copied Cells now report Excel's `A1:I10` / `H10`, `A1:J9` / `J8`
and `A1:I11` / `H10`. Still open: a copied bare or absent row leaves no GridCraft record, so
`x25-bare-row-over-untouched` and `x25-absent-row-over-untouched` still report `A1:I9`. Their
Batch 5 readbacks show no change in level, visibility, height or `ShowDetail` on rows 11/12, so
outline is not the cause. Pending Excel probe: save/reopen of pasted bare or absent rows.

Tests (`crates/engine/tests/it/inspect_extent.rs`) build each measured final state in code;
`crates/engine/tests/it/row_paste_outline.rs` reaches the outlined-group states through paste.

## X44 — Whole-line paste carries outline levels

Measured in Excel for Mac 16.115.2 (Batch 5, `Range.Copy`/`Range.Cut Destination:=`, no save).
Fixture of `x33-copy-rows-to-flat`, `x33-copy-rows-to-group`, `x33-cut-rows-to-flat` and
`x33-cut-rows-to-group`: rows 3:5 at OutlineLevel 2, hidden, under summary row 6
(`ShowDetail` false); rows 20:23 ungrouped; rows 30:33 at level 2, expanded, under row 34.
Whole rows 3:6 are copied or cut to 20:23 or 30:33.

| Readback after | Rows 20:22 / 30:32 | Row 23 / 33 | Row 34 | Source rows 3:6 after Cut |
|---|---|---|---|---|
| OutlineLevel | 2 (flat: 1 → 2; group: stays 2) | 1 (group: 2 → 1) | 1 | 1 |
| Hidden, height | true, 0 | false, 15 | false, 15 | false, 15 |
| ShowDetail | true | false | true | true (row 6: false → true) |
| UsedRange / Last Cell | Copy `A3:A34` / `A34`; Cut `A20:A34` / `A34` | | | |

The Batch 5 re-runs of the X25 cases read the same fields on rows and columns. Copying S rows
3:4 (level 1 hidden, level 2 hidden) to T row 8 turns T rows 8/9 from level 3/1 to 1/2, and
row 10, outside the paste, reads `ShowDetail` false; columns C:D to H do the same to H/I/J
(`x25-copy-rows-*`, `x25-copy-cols-*`, `x25-cut-*`, `x25-paste-special-all-rows`). A cut source
returns to level 1, visible and default size. A summary line outside the cut keeps
`ShowDetail` false: row 5, column E. A default source line resets the destination's level 3 to 1
(`x25-default-row-over-custom`, `x25-default-col-over-custom`). Insert Copied Cells gives new
rows 8/9 levels 1/2; row 11 reads `ShowDetail` true, consistent with group 9:10 containing a visible row.

Whole-line `edit.paste`, Paste Special All and Insert Copied Cells transfer each source line's
outline level and collapsed-summary marker with its size, visibility and style. A missing source
line resets them, and a same-workbook Cut resets them on vacated source lines. GridCraft
infers a collapsed marker on the adjacent summary if a fully hidden outline group ends at the
paste's last line (or starts at its first line with before-detail summaries). This rule gives
the measured `ShowDetail` false on row 10 / column J and the corresponding extent (X33 residual).
GridCraft represents `ShowDetail` false with the line's `collapsed` field and saves that field
in XLSX. After `x25-cut-rows-to-s-a8`, row 5 still reads false even without detail below it;
this supports retaining the marker independently of the current group. Undo restores the lines
and save/reopen keeps their outline state in GridCraft.

Batch 5 did not inspect Excel's saved XML or measure summary placement above/left, nesting,
or stale markers at the destination boundary. GridCraft does not clear a marker outside the
paste. A same-sheet Cut resets vacated lines before marking the destination boundary; an
object-model `Range.Cut` into the immediately preceding rows confirmed that the vacated line
can receive the collapsed marker (hidden level-2 rows 3:4 cut to 1:2, row 3 reads `ShowDetail` false).

AutoFill keeps the outline on the
destination; X64 measures a change in visibility, not in outlines. Paste Special modes other
than All, transposed, linked, filtered, tiled and drag-and-drop pastes keep their previous
behavior: they transfer no line formats.

### X65 — Whole-row Copy onto matching unlocked detail on a protected sheet

Excel for Mac 16.115.2, object-model measurement of a synthetic workbook: `Range.Copy`
with a destination copied rows 3:4 into rows 8:9 on two protected sheets. Both destinations
were unlocked through a row style; Format Columns was denied on both and Format Rows was
denied on one. Both accepted the copy: A8:A9 became `detail 3` / `detail 4`, rows 8 and 9
stayed hidden at levels 1 and 2 and 0 pt, and row 10 stayed visible at level 1 and 15 pt
while `ShowDetail` changed from true to false. Rows 7 and 11 were unchanged. Source row 5
also changed to `ShowDetail` false; the mechanism is unmeasured and GridCraft does not
reproduce that source-side effect.

Old X44 rule: even a marker-only write required Format Rows or Format Columns. New rule:
the below-detail summary marker can be set without Format Rows during a same-workbook plain
whole-row Copy/Paste onto already hidden rows whose line records would not change. The rows
must be unlocked, with formulas not hidden, through their row style, without conflicting
explicit cell styles. Every group sharing the summary marker must start inside the paste;
otherwise the exception could also mark a group that extends above the pasted rows.
Other line-format changes, protection checks, Cut, Paste Special and column transfers keep their
previous rules. Excel UI Paste was not measured; applying the object-model result to
GridCraft's shared Clipboard Paste path is an [inference].

## X23 — Sheet copy keeps tables

Move or Copy > Create a copy used to drop the copy's tables. The copy's structured references then named the original's tables, and so did its table slicers. Now the copy has its own tables, in one undoable edit. Each copied table keeps its range, style, options, totals row, columns and filter. It gets a fresh object id and its own identity, so a PivotTable bound to the original stays bound to the original.

Two public Excel-saved files show copy names ending in one more than the saved table id. For example, `Table6` became `Table69` (id 8) and `Table610` (id 9). GridCraft does not retain Excel's table ids; it writes sequential ids in sheet order. With `N` existing tables, its `k`th copy candidate starts at `N + k + 1`. It skips names taken by tables, defined names of any scope (including retained sheets), or imported slicer caches, case-insensitively.

Measured, Excel for Mac 16.115.2 (synthetic action probes):

| Probe | Excel readback | GridCraft behavior |
| --- | --- | --- |
| `x23-p1-copies` | With three original tables, the two tables on `Data` copy as `Sales5`, `Keys6`, then `Sales7`, `Keys8`. Copying the first copy gives `Sales59`, `Keys610`. Structured cell references follow the copies; `ROWS(Sales)` stays unchanged. References on the source and other sheets and in the workbook-scoped name stay unchanged. `[@Qty]*2` and `SUBTOTAL(109,[Qty])` keep their table-local spelling. Excel canonicalizes entered `SUM(Data!Sales[Qty])` to `SUM(Sales[Qty])` **before** the copy. | Same table names and structured-only cell retargeting. The test uses the canonical H4 formula; no change to GridCraft's qualified formula entry syntax. |
| `x23-p2-name-taken` | One table `Sales` and workbook name `Sales3`: the copy gets `Sales4`. | Same; the defined name reserves the first candidate. |
| `x23-p3-table-r` | Source `name=R`, `display_name=R_`; copy `R__3` in both properties. Formula changes from `SUM(R_[Qty])` to `SUM(R__3[Qty])`. | The table model stores the display spelling. Sheet copy of modeled `R_` inserts a separator to produce `R__3`; table rename and validation are unchanged. |
| `x23-p4-table-255` | `T` + 254 `x` becomes `T` + 252 `x` + `3` (254 characters); the copied formula uses that exact name. | Same; when the base plus suffix would exceed 255 characters, trim the base so the result fits 254. |

P1 also measured the defined-name bindings now implemented by X43: both locals follow `Sales5` or `Sales7` on the first two copies from `Data`, but stay on `Sales5` when `Data (2)` is copied. The copied cells still move to `Sales59`.

Sheet copy uses X27's `Workbook::table_name_taken` plus the names already allocated to this copy.

GridCraft retargets explicit structured references in the copied sheet's cells, calculated columns, custom totals, conditional formatting, data validation, and charts. The copy's table slicers follow its copied tables too (`Workbook::retarget_table_on_sheet`). Defined names are handled separately (see X35/X43 below). Table-local structured references with no table token need no rewrite; bare table-name formulas are left alone. The public sample also shows an explicit totals-row reference retargeted to `SUBTOTAL(109,Table69[Sales])`.

Slicers: a copied slicer drops its import provenance (cache name, marker and item options), as X19 documents. At save, X19's planner gives it a fresh `Slicer_<column>` cache name and a unique slicer name, and binds the cache to the copied table's written id. Save, reopen and save again keep the same tables, bindings and formulas. `scripts/parity/table_slicer_package_diff.py` was run on a synthetic copy against its re-save. The copy's cache `Slicer_Region2` resolves to the copied table `Sales3`, and the original's `Slicer_Region` resolves to `Sales`. The copy has slicer name `Region 2` and visible caption `Region`. The diff reports no difference, and the re-saved package is byte-identical.

Unmeasured in Excel:
- Whether Excel uses current table count or a table-id counter for naming. The measured sequence fits both; gapped ids, collisions across multiple tables in a single copy, and numbering when inserting before the source are unmeasured.
- Other invalid candidates (`AB` + `12` looks like a cell; GridCraft uses `AB_12`), an `R_` entered directly instead of normalized from `R`, and long-name boundaries other than the measured 255-character ASCII base and one-digit suffix (including Unicode length units).
- Structured references in conditional formatting, data validation, and charts. Rebinding a stored sheet-qualified structured reference was not measured: the probe's H4 was canonicalized before copying.
- The copied slicer's name, cache name and visible caption, including whether placing the copy before the original affects which one gets the unsuffixed name.
- Whether a copied PivotTable sourced from a table on the same sheet moves to the copy. Here it stays on the original, as before.
- Hyperlinks on the copy whose location is a table name. They are not rewritten.

## X35 — Sheet copy names (tabs and sheet-level copies of workbook names)

Base: X23 head `ddd2380538e78d5e67872771ec675aa45e532bc3`. Evidence: `x23-p1-copies` in `ACTION-RESULTS-BATCH4.md`, Excel for Mac 16.115.2. Three synthetic run sets agree on the tab and defined-name readback.

Measured (P1: `Data` and `Report` exist; copy `Data` after `Data`, copy `Data` to the end, then copy `Data (2)` to the end):

| Copy | Sheets before | Excel tab | Excel names on the copy | GridCraft |
| --- | --- | --- | --- | --- |
| 1, of `Data` | `Data`, `Report` | `Data (2)` | `Global` and `Local`, both `=SUM(Sales5[Qty])` | Same |
| 2, of `Data` | `Data`, `Data (2)`, `Report` | `Data (3)` | `Global` and `Local`, both `=SUM(Sales7[Qty])` | Same |
| 3, of `Data (2)` | `Data`, `Data (2)`, `Report`, `Data (3)` | `Data (4)` | `Global` and `Local`, both `=SUM(Sales5[Qty])`; the copied cells use `Sales59` | Tab same; X43 also preserves the two names' bindings |

In every copy, the workbook-scoped `Global` and `Data`'s `Local` remain `=SUM(Sales[Qty])`. Table names (`Sales5`/`Keys6`, `Sales7`/`Keys8`, `Sales59`/`Keys610`) are X23's and unchanged.

X35 originally numbered a spaced suffix from the lowest free number at or above 2. X43 replaces that inference using the Batch 5 readbacks below.

Sheet-level copies of workbook names: when a sheet is copied, each workbook-scoped name that refers to it gets a sheet-level copy on the copy. That copy has the same name, comment and hidden flag, and the copy's sheet name and table names in its formula. It is written with the copy's `localSheetId` and reopens with that scope. Within the copy, it shadows the workbook name, as Excel's readback shows. The copy is part of the same undoable edit as the sheet copy, so undo removes it along with the sheet. Inferred, not measured:
- "Refers to the sheet" means the formula names the sheet (a qualified reference or name; 3-D span ends follow the rename rule already applied to the sheet's own names) or has an explicit structured reference to one of the sheet's tables. A bare table name (`=ROWS(Sales)`), a constant and references to other sheets or their tables give no copy. Only structured references were measured.
- A name the source sheet already defines (copy 3: `Data (2)!Global`) is copied from that sheet-level definition, not again from the workbook name. P1 fits this: copy 3 has one `Global`. If an imported file contains duplicate names within a scope, only its first definition is eligible, matching GridCraft's name lookup.
- Workbook names starting with `_xl` (Excel's internal names, such as `_xlchart.*`) do not gain sheet-local copies.

X43 supersedes X35's decision to retarget inherited local names even on a copy of a copy.

Out of scope: P3's reserved `R` and split `name`/`displayName` surface (see X43 below).

X35 introduced sheet-level definitions of workbook names that refer to the source and stopped appending a second suffix to an already numbered tab such as `Data (2)`.

Tests: `crates/engine/src/tests/sheet_copy_names.rs` covers the P1 sequence (tabs, tables, names and their values), the reference cases, undo/redo across two copies, and XLSX `localSheetId` and reopen before and after moving and deleting tabs. `sheet_copy_tables.rs` now expects `Data (4)` for its copies of copies. X43 replaced X35's inferred numbering tests with the Batch 5 readbacks.

## X43 — Increment numbered copy tabs; preserve inherited local table bindings

Batch 5, Excel for Mac 16.115.2, synthetic staged read-only fixtures. The independent readbacks show:

| Case | Source and result |
| --- | --- |
| `x35-number-gap` | `Data (3)` → `Data (4)` even with `Data (2)` free. |
| `x35-number-year` | `Budget (2019)` → `Budget (2020)`. |
| `x35-number-glued` | `Q(2)` → `Q(3)` with no added space. |
| `x35-number-31-chars` | `ABCDEFGHIJKLMNOPQRSTUVWXYZabcde` → `ABCDEFGHIJKLMNOPQRSTUVWXYZa (2)` (31 characters). |
| `x35-total-copy`, `x35-copy-of-copy` | `Data` → `Data (2)` → `Data (3)`; tables `Sales5` → `Sales53` → `Sales534`. On both copies the local `Total` reads `=SUM(Sales53[Qty])`, whereas H1 on each sheet names that sheet's own table. Workbook `Total` remains `=SUM(Sales5[Qty])`. |

The inferred naming rule starts after the source's trailing parenthesised number, keeping the separator (since X63, only while the incremented name fits in 31 characters), and skips occupied candidates (Batch 4 P1 skips `Data (3)` when copying `Data (2)`). Without a numbered suffix, start with ` (2)`. Only a single ASCII space counts as the separator; any other character before `(` stays part of the base, as in `Q(2)`. The base is kept verbatim unless it must be shortened; only a shortened base loses trailing whitespace. The 31-character limit was confirmed for an ASCII base; existing case-folded collision checks, including preserved tabs, are unchanged. Not measured, kept from X35: a malformed suffix (`Q (2a)`, `Q ()`) or a bare parenthesised number (`(2)`) gets ` (2)` appended; a spaced suffix with a leading zero, including `(0)`, or one too large for a 64-bit count restarts at ` (2)` after its base (`Data (02)` → `Data (2)`). A glued suffix in those cases is treated as part of the base (`Q(0)` → `Q(0) (2)`). If the incremented number reaches the 64-bit limit while every candidate is taken, numbering restarts at ` (2)` after the whole source name.

Also unmeasured: GridCraft uses `Sheet` when the whole base is whitespace or shortening leaves only whitespace (for example, a tab named `   ` copies to `Sheet (2)`).

An original sheet's local names and newly localized workbook names follow the copied tables. When copying a sheet that was itself copied in this session, every name in the source sheet's local scope keeps its table reference; sheet qualifiers are still adjusted as before. That includes a local name the user defined on the copy after it was made, which no probe measured. Inferred, not measured: a workbook name that is newly localized on a copy of a copy (one the source sheet does not shadow) still follows the new tables, as do cells and other table consumers (measured for cells). Workbook names are never rewritten. GridCraft tracks whether the sheet was copied only in memory (`Sheet::copied_in_session`, not written to XLSX or JSON). Undo and redo restore it with the sheet, and renaming or moving the copy keeps it. After save and reopen, GridCraft treats the source as an original for name binding. Excel's behavior on a copy after save and reopen remains unmeasured, as do later edits to the names in these sequences.

Published behavior changes (from X35's `24e48086`): copying `Data (3)` when `Data (2)` is free gives `Data (4)` (was `Data (2)`). `Budget (2019)` copies to `Budget (2020)` (was `Budget (2)`), and `Q(2)` to `Q(3)` (was `Q(2) (2)`). On a copy of an in-session copy, the inherited local names keep the source copy's table: P1's `'Data (4)'!Global` and `'Data (4)'!Local` are now `=SUM(Sales5[Qty])` (were `=SUM(Sales59[Qty])`), and Batch 5's `'Data (3)'!Total` is `=SUM(Sales53[Qty])` (was `=SUM(Sales534[Qty])`). Cell formulas are unchanged.

No X23 table-name allocator change was needed. P3's copy of formula-visible `R_` still produces `R__3`. Excel's raw `AB` → `R` object-model rename splits `name=R` / `display_name=R_`; GridCraft's `table.rename` rejects `R` as invalid and retains the single-name Table Design model. P1's entry of `=SUM(Data!Sales[Qty])` already works: Excel and GridCraft both expose `=SUM(Sales[Qty])` with value 18.

Tests build the workbooks in code in `crates/engine/src/tests/sheet_copy_names.rs` and `sheet_copy_tables.rs`.

## X63 — Spaced suffix when a sheet copy name is too long

Excel for Mac 16.115.2, object-model measurement of a synthetic workbook: copying the only sheet, `ABCDEFGHIJKLMNOPQRSTUVWXYZab(9)`, after itself gives `ABCDEFGHIJKLMNOPQRSTUVWXYZ (10)`. The previous rule always kept the separator when shortening the base, giving `ABCDEFGHIJKLMNOPQRSTUVWXYZa(10)`.

**[inference]** Keep the original separator when an incremented candidate fits in 31 characters; when it would exceed 31 characters, shorten the base to fit a spaced suffix ` (N)`. The overflow rule comes from one ASCII case. `Data  (3)` → `Data  (4)` and `X　(3)` → `X　(4)` confirm that a base needing no shortening keeps its whitespace. The existing numbering readbacks and the 31-character unsuffixed case are unchanged. Unmeasured consequences: each candidate is checked separately, so a taken glued name that fits can move to a longer number in the spaced form (with `ABCDEFGHIJKLMNOPQRSTUVWXYZab(9)` taken, copying `ABCDEFGHIJKLMNOPQRSTUVWXYZab(8)` gives `ABCDEFGHIJKLMNOPQRSTUVWXYZ (10)`), later copies and copies of copies continue in the spaced form past taken names, and a shortened base still loses trailing whitespace. Length is counted in Unicode scalar values, as sheet rename validates it; non-ASCII limits were not measured.

## X22 — Table rename follows references

[Microsoft's structured-reference guidance](https://support.microsoft.com/en-us/excel/using-structured-references-with-excel-tables), under “Rename a table or column,” says Excel automatically changes the name in all structured references used in the workbook. Microsoft documents structured references in [calculated columns](https://support.microsoft.com/en-us/excel/use-calculated-columns-in-an-excel-table) and the [Total Row](https://support.microsoft.com/en-us/excel/get-started/total-the-data-in-an-excel-table), and Excel tables as [PivotTable sources](https://support.microsoft.com/en-us/excel/get-started/create-a-pivottable-to-analyze-worksheet-data). The PivotTable documentation does not say what its source property returns after rename; that Excel readback remains unmeasured.

In GridCraft, the same undoable edit updates cell and defined-name formulas, calculated-column and custom-total formulas, table slicers, and PivotTable sources that directly name the table. Names scoped to retained chart, dialog and macro sheets also follow the rename; their sheets' opaque parts and VBA do not.

Interactive rename and X17's XLSX repair share their modeled-consumer traversal but resolve against the original workbook under different rules. Rename respects workbook lookup and what a PivotTable's definition binding resolves to, including a same-named table that took a deleted bound table's place. When the replacement is renamed, the save warning still names the deleted table as the old source. X17 retains its original duplicate-table ownership and unbound-token capture rules. Bare tokens shadowed by a defined name or lexical binder are not treated as table references. Quoted strings, ordinary totals labels, and explicitly unresolved imported PivotTable sources are not changed.

Unmeasured GridCraft choices, pending Excel readback:

- An ambiguous caller-dependent bare token in a workbook name (a sheet-scoped defined name shares the table's old name, which a valid file cannot hold) is left alone; use an explicit structured reference when a name should always refer to the same table.
- A bare table token whose new spelling a LET or LAMBDA binder in scope would capture becomes `NewName[]`, the same data body.
- A rewritten formula is reprinted from its parse: the table token changes, `[[#This Row],[Col]]` displays as `[@Col]` (files still hold the long form), and insignificant whitespace is dropped. Calls of the workbook's LAMBDA names take the names' spelling, in cells (including cells read from a native file) and in formula text alike. Calls of built-ins and of LET or LAMBDA binders in scope are not respelled to a workbook name. Formulas without a reference to the table keep their text.

Batch 3 measured internal hyperlink sub-addresses in Excel for Mac 16.115.2: `Sales[Amount]`, `Sales`, and `SalesAmt` all stayed unchanged when `Sales` was renamed to `Revenue`. GridCraft likewise leaves them unchanged. Direct structured references in conditional formatting, data validation, chart series, sparklines, and form-control links remain under the interim no-rewrite policy (`REWRITE_FORMULA_OBJECTS_PENDING_EXCEL_MEASUREMENT` in `TableRename::apply`). X17 still repairs modeled text for these objects and hyperlinks on XLSX open and save. Python `xl()` literals and opaque package content are outside the structured-formula rewrite.

**Open definition-entry gap.** In Batch 3, the Excel object model already read back `=Data!$B$2:$B$3` from `RefersTo` immediately after assigning `=Sales[Amount]`; that absolute range stayed unchanged across the table rename. GridCraft stores `=Sales[Amount]` at definition time and rewrites it to `=Revenue[Amount]` on rename. This difference begins at definition entry/readback, not at rename. Batch 4 tests file-seeded names separately; X30 does not change name storage.

## X30 — Built-in call spelling

**Measured (Batch 3, Excel for Mac 16.115.2).** With a workbook name `IsRef` defined as `=LAMBDA(x,FALSE)`, entered formulas `=ISREF(A1)` and `=isref(A1)` both read back as `=ISREF(A1)` and returned `TRUE`. This held both for an edited name and for a name seeded in workbook XML. With the non-built-in name `MyFn` defined as `=LAMBDA(x,x+1)`, `=myfn(1)` read back as `=MyFn(1)` and returned `2`.

**GridCraft rule.** The same built-in catalog protects call spelling on entry, XLSX import, and table rename. A matching workbook LAMBDA cannot change a built-in's uppercase spelling, but other LAMBDA calls still take the defined name's spelling. Applying the rule to all cataloged functions and to formulas already present at import generalizes the measured entry behavior. Evaluation of an already-stored mixed-case built-in AST uses the same semantics as its uppercase spelling without rewriting the stored text. Batch 3 did not measure mixed-case built-in calls seeded in formula XML; this is an inferred compatibility rule. Explicit user-defined call markers retain their meaning.

**Import gap, closed by X42.** X30 read both `TRIMRANGE(1)` and `_xlfn.TRIMRANGE(1)` in formula XML as built-in calls when a workbook LAMBDA `TrimRange` existed. Batch 5 measured Excel reading the unprefixed call as the LAMBDA; see X42.

## X42 — Newer-function calls that share a workbook LAMBDA's name

**Measured (Batch 5, Excel for Mac 16.115.2, `x30-lambda-collisions`; read at open, nothing saved).** Workbook names `TrimRange` and `VStack` hold `_xlfn.LAMBDA(_xlpm.x,"lam")`. The fixture's formula XML and Excel's readbacks:

| cell | formula XML | value | `Range.Formula` |
|---|---|---|---|
| A1 | `TRIMRANGE(1)` | `lam` | `=TrimRange(1)` |
| A2 | `_xlfn.TRIMRANGE(1)` | 1 | `=TRIMRANGE(1)` |
| A3 | `VSTACK(1)` | `lam` | `=VStack(1)` |
| A4 | `_xlfn.VSTACK(1)` | 1 | `=VSTACK(1)` |
| A5 | `_xludf.VSTACK(1)` | `lam` | `=VStack(1)` |
| A6 | `_xlfn.LET(_xlpm.vstack,_xlfn.LAMBDA(_xlpm.x,5),_xlpm.vstack(1))` | 5 | `=LET(vstack,LAMBDA(x,5),vstack(1))` |

This contradicts X30's published rule that the built-in wins for unprefixed calls.
Excel's `Range.Formula2` added a leading `@` to every formula in the table, including the LET call.

**GridCraft rule.** These are the functions the file format writes with `_xlfn.` (the writer's newer-function list, now `gridcraft_formula::file_prefix`, which the reader, the evaluator and the writer share).
- XLSX open: an unprefixed cell-formula call binds to a LAMBDA name of the same spelling if the visible definition holds a LAMBDA. A sheet-level name takes precedence, even if it holds no LAMBDA. The reader stores bound calls as `_xludf.<Name>`. `_xlfn.` normally selects the built-in; see the lexical exception below.
- Model and evaluator: `_xludf.Name(…)` calls the workbook name `Name` (sheet scope first, then workbook), never a LET/LAMBDA variable or the built-in. Its dependencies and link checks follow the name's definition. An unprefixed call in the model is the built-in. A LET or LAMBDA variable that holds a LAMBDA comes before a newer function of its name, so A6 gives 5.
- Spelling: `_xludf.` calls take the visible defined name's casing (`_xludf.VSTACK` → `_xludf.VStack`) on import, entry and table rename. Explicit cell calls follow a rename of their resolved definition; built-in calls do not.
- Save: a name-bound call is written `_xludf.VStack(1)`, and a built-in call `_xlfn.VSTACK(1)`. Reopening gives the same bindings in GridCraft, and Excel reads both spellings as measured (A5, A4).
- Legacy formulas without dynamic-array metadata use implicit intersection for both built-in and explicit name calls that may return arrays. For example, the stored text is `=@_xludf.TrimRange(1)`; `cell.get`, `sheet.read` and `FORMULATEXT` expose it. The formula bar hides `_xludf.`. The writer removes the implied `@` in legacy XML without adding dynamic metadata; dynamic calls remain dynamic.

**Why `_xludf.` and not unprefixed.** `_xludf.` is GridCraft's existing marker for a user-defined call (#726). The parser keeps it, the writer writes it unchanged, and the editor hides and restores it, so no new model state is needed. Excel measurably reads it as the name (A5). An unprefixed spelling would need the writer to know each call's binding. Other readers that apply the file format's rule would also take an unprefixed call as the built-in.

**Unmeasured in Excel.**
- Older functions (no `_xlfn.` prefix in files, e.g. `ISREF`) with a same-named LAMBDA keep X30's rule: the built-in. A LET-bound call of an older function, such as `LET(sum,LAMBDA(x,5),sum(1))`, also stays the built-in (1).
- Typed entry: `=vstack(1)` stays the built-in, spelled `VSTACK`, and `=_xludf.vstack(1)` calls the name. The LET rule is in the evaluator, so a typed `LET(vstack,LAMBDA(x,5),vstack(1))` also gives 5. Excel measured that formula only as read from a file.
- A same-named defined name that holds no LAMBDA leaves the call with the built-in. Unprefixed calls inside defined names, conditional formats, validation and chart formulas are read as before. Sheet-level LAMBDA names bind like workbook-level ones from their own sheet, which is an inference.
- Excel's saved spelling for these calls (no workbook was saved). `.xls`, `.xlsb` and ODS import are unchanged.
- Unsupported newer built-ins such as `_xlfn.TRANSLATE(1)` give the same result as when no colliding name exists, and retain the built-in spelling on save. Typed `translate(1)` likewise gives the unsupported-function result instead of calling the LAMBDA, consistent with typed entry binding to the built-in. An unprefixed `TRANSLATE(1)` in file XML still binds to a visible LAMBDA and is saved as `_xludf.Translate(1)`.
- A call of a LET variable shows in upper case (`VSTACK(1)`; Excel shows `vstack(1)`). An explicitly `_xlfn.`-prefixed call inside a LET with a same-named lexical LAMBDA was unmeasured here and used that LAMBDA; Batch 6 measured it and X61 changed it to the built-in (see X61).
- Mixed bindings on rename: GridCraft rewrites a workbook-scoped name body even if the old name resolved to a sheet-local definition for some callers. This matches the existing behavior for plain name references; those callers can therefore switch to the renamed global definition. Excel behavior is unmeasured.

## X61 — An explicitly qualified built-in inside LET

**Measured (Batch 6, Excel for Mac 16.115.2, `x42-let-prefixed`; read at open, nothing saved).** The cell XML `_xlfn.LET(_xlpm.vstack,_xlfn.LAMBDA(_xlpm.x,5),_xlfn.VSTACK(1))` (no defined names) reads back as `Range.Formula` `=LET(vstack,LAMBDA(x,5),VSTACK(1))`, `Formula2` `=@LET(vstack,LAMBDA(x,5),VSTACK(1))`, value 1. The explicitly qualified call is the built-in although LET binds `vstack`. X42 gave 5 (the lexical LAMBDA).

**Old rule → new rule.** Old: the parser dropped every `_xlfn.`, so a qualified call inside LET was the same model call as an unprefixed one and a same-named LET or LAMBDA variable holding a LAMBDA took it. New: a `_xlfn.` (or `_xlfn._xlws.`) call of a newer function keeps its file prefix in the model, spelled `_xlfn.VSTACK` / `_xlfn._xlws.FILTER`, exactly where a LET name or LAMBDA parameter of that name is in scope (a LET name from after its value expression; `_xlpm.` names count). There the evaluator calls the built-in and never the variable (`gridcraft_formula::qualified_builtin`). Everywhere else `_xlfn.` is dropped as before, so `LET(a,1,_xlfn.VSTACK(a))` is stored `LET(a,1,VSTACK(a))`.

**Mechanism.** It extends X42's: a file prefix carried on the call name itself, which the parser keeps, the writer writes unchanged and the formula bar hides and restores, as with `_xludf.`. No new model state.
- Open: the reader parses the file text; the qualification survives into the stored text `@LET(vstack,LAMBDA(x,5),_xlfn.VSTACK(1))` (the legacy `@` is X42's implicit intersection) and the value is 1. Because the canonical text keeps a file-only spelling, the imported formula-bar layout is not kept (as for `_xludf.`).
- Edit display: the editor shows `=LET(vstack,LAMBDA(x,5),VSTACK(1))`, like Excel. Confirming it unchanged keeps the qualified call; `cell.get`, `sheet.read` and FORMULATEXT expose `_xlfn.VSTACK`, and re-entering that text keeps it. Typing the shown text into another cell gives the unprefixed call, which the LET variable takes (5).
- Save: written `_xlfn.LET(_xlpm.vstack,_xlfn.LAMBDA(_xlpm.x,5),_xlfn.VSTACK(1))`; an unprefixed lexical call is still written `_xlpm.VSTACK(1)`. This also applies when the local variable shadows `LET` or `LAMBDA`: its calls use `_xlpm.`, while explicitly qualified binder calls keep `_xlfn.`. Row and column edits and copy/paste keep the qualification. Excel's saved spelling and these edit paths were not measured ([inference]).

**Unchanged (controls).** Batch 5 `x30-lambda-collisions`: the unprefixed call inside LET is the variable (5); `_xlfn.VSTACK(1)` at workbook scope is the built-in (1); `_xludf.VSTACK(1)` is the workbook LAMBDA. Batch 6 `x42-typed-vstack`: typed `=VStack(1)` beside a workbook LAMBDA `VStack` is stored `VSTACK(1)` and gives 1.

**Unmeasured ([inference]).** A LAMBDA parameter shadows like a LET name, and typed `_xlfn.` entry inside LET follows the same rule as file text. A qualified newer function GridCraft doesn't implement gives `#NAME?` rather than the variable. Older functions (no file prefix) are unaffected: the parser drops a `_xlfn.` on them and the variable never takes them (X42).

Qualified LET and LAMBDA still introduce locals, and qualified calls in a LAMBDA tail use built-in dispatch. `_xlfn.SINGLE(x)` still decodes to `@x`; `_xlws.` alone keeps its previous normalization and does not force built-in dispatch. These extensions were not measured in Excel ([inference]). Code that recognizes a call by name (the parser, Spanish input, defined-name and table renames, LAMBDA-call spelling, XLSX parameter spelling, name export and implicit-intersection analysis) goes through one rule, `gridcraft_formula::builtin_identity` (`_xlfn.LET` → `LET`).

XLSX export applies the same parameter spelling to qualified and bare binders, and excludes a qualified LAMBDA from shared-formula runs just like a bare LAMBDA ([inference]).

Known gap (unmeasured): a defined name's body can lose `_xlfn.` at parse time and is evaluated in the caller's LET/LAMBDA bindings, so a same-named binding can capture its call.

## X36 — Structured-reference entry and display text

**Measured (Batch 4, Excel for Mac 16.115.2, `x23-p1-copies`).** Excel accepted `=SUM(Data!Sales[Qty])` in `Data!H4`; `Range.Formula` returned `=SUM(Sales[Qty])` and the value was 18. In the table, the total formula read back as `=SUBTOTAL(109,[Qty])` and the calculated-column formula as `=[@Qty]*2`; those spellings persisted on copies, while the outside formula named the copied table. The run did not measure the formula bar or the workbook XML Excel writes.

**GridCraft choices.** Entry also accepts quoted sheet names, case-insensitive matches, cross-sheet entry, localized input and `[0]` (the current workbook). The sheet must own the resolved table; missing or mismatched names, linked workbooks and 3-D sheet qualifiers are rejected rather than silently dropping the qualifier. After validation, GridCraft stores the existing table-qualified structured reference. File and defined-name parsing are unchanged.

The formula bar, editor, Show Formulas and formula readback (`cell.get` and `sheet.read`) omit the identifier only for references bound to the cell's containing table, including its total row. Other table identifiers and text literals are kept. Like [Microsoft's structured-reference grammar](https://learn.microsoft.com/en-us/openspecs/office_standards/ms-oe376/bcd72180-31a3-423b-8f83-d224b2286da3), re-entry of the short form binds it to the containing table: cell entry stores a reference typed without a table name inside a table with that table's name, so confirming the shown text stores the formula it came from, the file keeps the table name, and the formula keeps its table when it is cut out of it (unmeasured: whether Excel stores the name for such typed input). Typed outside every table, such a reference is refused (X46). A structured reference on the right of the intersection operator that would be shown starting with `[` keeps its table name, because the bracket would otherwise attach to the word before the separator. Display does not rewrite stored expressions or change the XLSX writer; tests check that input with explicit table identifiers still writes them and that the writer keeps its long `#This Row` spelling. Ctrl+' (formula from the cell above) spells the copied formula for the cell it goes into, so a total row's `=SUBTOTAL(109,[Qty])` arrives below the table as `=SUBTOTAL(109,Table1[Qty])` (unmeasured).

Unmeasured in Excel: range fill (Ctrl+Enter) across table boundaries and Ctrl+' with localized formula syntax. GridCraft binds the short form independently at each fill destination (since X46 a destination outside every table refuses the whole fill), and Ctrl+' uses the editor's language for function names and separators.

Copying the table itself and retargeting its formulas depend on X23; X36 does not change sheet-copy behavior on its own.

X22 and X23 conflict in `crates/model/src/workbook.rs`: keep X22's `Workbook::rename_table` delegation to `table_refs::TableRename` and retain X23's `Workbook::retarget_table_on_sheet` path with its local helpers (X23's workbook-local `TableRename` struct, which sheet copy builds with `wb: None`, plus `might_use_table` and `set_formulas`); do not restore X23's older workbook-rename body.

**GridCraft trial (not an Excel measurement).** A scratch merge of X36 (`545f39bc`) and X23 (`ddd23805`) used that rule and kept both sets of documentation. The `sheet_copy_tables` run passed all 14 X23 tests plus one synthetic X36 probe. On the copy, `cell.get` returned `=SUBTOTAL(109,[Qty])` and `=[@Qty]*2`; the stored formulas and worksheet XML used the copied table's name, as did the outside `SUM` formula.
The same trial passed all 10 engine tests selected by `table_rename` and the model's `rename_table_keeps_the_array_range_of_a_formula_it_rewrites` test.

## X46 — Typed bare structured references outside every table

**Measured (Batch 5, Excel for Mac 16.115.2, `x36-short-structured-refs`; table `Sales` (Region, Qty, empty Dbl and Sub) on `Data`).** Writing `=SUM([Qty])` to F2, outside the table, was refused: Excel acknowledged the write, but F2's `Formula` and `Formula2` stayed empty, while the other writes in the same session succeeded. In the table, `=[@Qty]*2` (C2) and `=SUBTOTAL(109,[Qty])` (D2) were stored as typed, read back as typed, and filled their columns (C3 and C4 = 10 and 4; D3 and D4 = 10). This contradicts X36's rule that a bare reference outside every table is entered as typed.

**GridCraft rule.** Typing a formula with a structured reference without a table name (`[Qty]`, `[@Qty]`, `[[#Headers],[Qty]]`) into a cell with no table to bind it to is refused like any other formula that can't be entered. Only `=SUM([Qty])` was measured; the other short forms follow the same grammar rule (a table name may be left out only inside its table). The error starts with "There's a problem with this formula:" and names the reference; the cell, the rest of the command's cells and the undo stack are left unchanged. The editor keeps the draft open with the message, as it does for other refused formulas. In a table, X36's binding to the containing table is unchanged. A cell whose table is not found by its own name (duplicate table names in a damaged file) has no table to bind to either, so it refuses the formula too.

**GridCraft entry routes (route-specific behavior was not measured in Excel):**
- `cell.set`, including `array: true`: the formula bar and in-cell editor commit through it (Enter, Tab, Ctrl+Shift+Enter, and a Ctrl+' draft once confirmed).
- `range.setValues`, with or without `parse`: one refused cell refuses the whole write.
- `range.fill`: Ctrl+Enter in the editor. GridCraft choice, unmeasured in Excel: any destination outside every table refuses the whole fill, including destinations in a table (Excel was not measured filling across a table boundary; the choice follows from each outside cell being refused on its own).
- `formulas.autoSum`: generated formulas use the same validation when written to one or several cells; a refusal leaves every destination unchanged.

The CLI (`gridcraft-cli run --cmd`/`--script`), MCP, control protocol and recorded scripts run these same engine commands, so the refusal applies there. `formulas.evaluate` stores nothing and is unchanged.

**Kept, unmeasured.** These keep entering or reading the formula as written: file import of such formulas, read as stored and saved back unchanged (tested for XLSX); pasted text, Replace, Text to Columns and scenarios (`input_to_cell`); copy/paste and fill of cells that produce them; defined names; and conditional-formatting and data-validation formulas.

## X37 — Form check boxes

Base: published X11 form drop-downs head `b435c44f`. Legacy form check boxes become `ControlKind::Check` (`CheckState` unchecked/checked/mixed, caption, link, `no_three_d`, kept macro, caption markup), following the drop-down's path end to end; cell checkboxes (`checkbox` number format, `feature_bags.rs`) are untouched.

- `crates/model/src/features.rs`: `ControlKind::Check`, `CheckState`, `CaptionMarkup`, `CheckVmlLook` and the check box fields on `FormControl`.
- `crates/xlsx/src/controls.rs`: reads x14 `formControlPr objectType="CheckBox"` (`checked`, `fmlaLink`, `noThreeD`, `lockText`) with VML fallback, and VML-only `ObjectType="Checkbox"` shapes (`x:Checked`, `x:FmlaLink`, `x:FmlaMacro`, `x:NoThreeD`, caption). Writes the properties part, worksheet control, VML and DrawingML stand-in. For ordinary names, VML keeps the name in `id` and the shared numeric shape identifier in `o:spid`, including when generated and opaque shapes share a drawing. Names that look like shape numbers rely on the worksheet control name. Plain caption whitespace and macro text survive both import paths; unsupported rich captions, conflicting types and settings outside the model stay in pass-through.
- The VML writer retains explicit caption locks and tight wrapping, and writes an imported check box back with the look its shape had (`CheckVmlLook`): paint attributes, `v:fill`, `o:lock` (including its aspect-ratio and text locks) and `v:path` as read or left out, and `x:AutoFill`/`x:AutoLine False` and `x:TextVAlign Center` as read. The worksheet control's `autoFill`/`autoLine` are kept independently of the VML; VML-only imports use their VML flags for the generated worksheet entry. Worksheet entries without explicit `defaultSize="0"` and `autoPict="0"`, or with unsupported explicit flag values, stay in pass-through. The x14 caption lock keeps its own value when both parts exist. GridCraft does not enforce the VML aspect lock when resizing. Inch- and point-based VML styles use the same cell-anchor geometry on import. Observed paint values on explicitly unpainted shapes do not prevent editing; unsupported paint, hidden or flipped geometry, image data, and unsupported text-box settings stay in pass-through.
- `crates/engine/src/cmd/controls.rs`: `insert.checkBoxControl`; `control.list` reports `kind: "checkBox"`, `value` (0/1/2), `state`, `text`, `link`, `threeD`; `control.setValue` takes `false`/`true`, 0/1/2 or the state name (it reuses the slider/drop-down convention rather than `control.press`, which stays the button's run-an-action command, so the state is explicit and scripts can set mixed). `control.format` sets caption, state, link and `threeD`. Linked-cell writes go through `cell.set`, so Undo, protection (a locked linked cell on a protected sheet refuses the change) and the linked-cell sync behave as for sliders and drop-downs; links move with structural edits and renames through the shared control-link rewrite.
- `crates/ui-egui/src/{form_controls,control_ui}.rs`, `ribbon/insert.rs`: draws the box, tick or mixed shading and caption; a click or Space toggles (mixed → checked); Format Control has caption, state, cell link and 3-D shading; Insert > Controls has Check Box.

Public corpus (GridCraft CLI `control.list`, 46 workbooks): the review fixes raised editable legacy check boxes from 536 to 1,185 of 1,231. By comparing editable counts with VML checkbox counts, fully editable workbooks rose from 16 to 36, partial fell from 11 to 6, and none-editable fell from 19 to 4. No workbook lost editable check boxes, and the CLI reported no errors. This measures import coverage, not Excel rendering or round-trip fidelity.

Measured (Excel object model, synthetic workbook): Excel lists all three VML-only check boxes `GC Check 1..3` by name at every stage.

Documented, not measured (Microsoft's form check box documentation, ECMA-376, [MS-OI29500], [MS-XLSX]):

- the linked cell gets TRUE when checked, FALSE when cleared and #N/A when mixed (Excel's linked-cell readback failed in the measurement run);
- GridCraft's inverse sync is its own choice: a linked cell holding TRUE/FALSE/#N/A, or a number (0 → cleared, other → checked), moves the box; text, empty cells and other errors leave it alone;
- a click on a mixed box checks it (GridCraft's choice, inferred; not documented or measured);
- `x:Checked` 0/1/2 and `checked` Unchecked/Checked/Mixed, `noThreeD` / `x:NoThreeD` and the VML caption `<div>`/`<font>`, as the specs describe them. The defaults written for a new check box (`autoFill="0" autoLine="0"`, `lockText="1"`, `x:AutoLine False`, `x:TextVAlign Center`) are inferred from the specs' examples, not measured;
- An existing x14 properties part without `lockText` stays unlocked (MS-XLSX `CT_FormControlPr`). In VML, explicit false `MoveWithCells`/`SizeWithCells` flags behave like omission under Excel's reversed flag convention (MS-OI29500 §§19.4.2.42, 19.4.2.59). The rewritten files are tested in GridCraft; Excel readback of the rewritten geometry, caption layout, and names has not been measured.
- a check box's macro is kept as written and never run (GridCraft's choice, as for VBA);
- with no link, a check box on a protected sheet still toggles, as other controls do; that matches GridCraft's existing control rule, not a measurement.

## X24 — Drawing placement after row autofit

- Mechanism: `crates/xlsx/src/drawing.rs` resolved each anchor to the model's cell, offset and pixel size while the sheet still had the heights the file saved; `crates/engine/src/io.rs` `fit_imported_rows` (Mac fit, the Legacy grow-only fit and the oversized-font fit of #833) ran afterwards. Two-cell objects kept their stale height, and `absoluteAnchor` objects, stored cell-relative, moved with rows above them. Stored X18 markers kept the file right; display, print/PDF, `display --json` and rebuilt markers used the stale box.
- `crates/model/src/drawing_file.rs`: `DrawingPlacement::anchor` is the one placement-to-anchor conversion (it replaces the reader's `placement_to_anchor`). `crates/model/src/line_follow.rs`: `Sheet::place_after_open_sizing` re-resolves top-level objects with a stored placement over the final lines and keeps `DrawingFile::anchor` and group file anchors current, so the XLSX writer still emits the original marker values and `editAs`; objects without a stored placement (chart `userShapes`, form controls) follow by mode. `Sheet::follow_line_sizes` applies `ST_EditAs` to later line-size changes; hide/unhide is excluded on purpose.
- `crates/engine/src/cmd.rs` `commit`: non-restructured sheets follow the command's own line changes before the row fit, skipping the objects the command placed itself (X28); every sheet then follows its row fit. `discard_placement_after_line_changes` is unchanged and still decides which stored placements survive.
- In-app resizing uses a live two-cell placement for move-and-size drawings, including remapped placements during a post-shift row fit. A marker retains its named row or column even when its offset crosses into another cell or its position coincides with zero-height rows. Model-only drawings and drawings whose file placement is stale infer the far corner from the old box.
- Internal reanchoring of fixed drawings and group members preserves sheet coordinates beyond the object-command input cap (10 million pixels); the input cap itself is unchanged.
- Evidence: ECMA-376 Part 1, 20.5.2.33 `twoCellAnchor`, 20.5.2.24 `oneCellAnchor`, 20.5.2.1 `absoluteAnchor`, 20.5.3.2 `ST_EditAs` (spec-derived). Whether Excel for Mac's own open-time fit counts as a resize for `editAs="oneCell"`/`"absolute"` two-cell anchors is unmeasured; GridCraft places them from both markers.
- Known gaps outside X24:
- Chart `userShapes` are flattened into sheet drawings on import, so they do not retain ownership by or stay relative to the chart as it moves.
- Collapsed imported group member boxes are recovered from child coordinates in X38 below.
- Stored far markers are honoured only until the first resize inside the drawing's span. After that, X18 drops the stored placement and the far corner is recomputed from pixels, so a far marker whose offset runs into a later row, or that sits on a zero-height boundary, loses its named row on a later resize. Excel's behaviour across repeated resizes is unmeasured.

## X28 — Drawing sort settle detection

- `crates/engine/src/cmd.rs`: `Ctx::placed` records the floating objects a command placed itself (sheet uid and object). The commit no longer infers this by comparing an object's anchor with its pre-command anchor. `sheet::follow_line_changes` follows the command's own line changes for everything not in `placed`, before the row fit. The fit is then followed for every object on its sheet, from the lines each fitted row had before, which are recorded only when a fit changes a row. Restructured and other sheets now share that fit path. Groups are left out of the pre-fit follow when they or any member is in `placed`, and they follow the fit like any object.
- `crates/engine/src/cmd/data/sort.rs`: `sorted_anchor` returns `None` for objects the sort leaves where they are (absolute ones, ones outside the sorted block). Every object it re-anchors goes into `placed`, even when its anchor comes out unchanged. `Sheet::object_refs` (model) names the objects in `object_anchors` order.
- Before the row fit, sort drops a placed drawing's saved markers if they no longer describe its editable anchor on the sorted grid. An unchanged anchor alone does not make the old markers valid.
- Which objects a sort moves, and where it puts them, are unchanged. Excel's own sort-with-shapes behaviour is unmeasured.
- Groups straddling the sort block are unmeasured. On the base, a group followed the pre-fit line changes when all its editable anchors were unchanged. X28 skips that follow if the sort placed any member, even when the member's editable anchor is unchanged.
- X34 below supersedes X28's member-level sort placement for grouped drawings.

## X34 — Grouped shapes stay in place during sort

- **Measured:** In the Batch 4 `x28-group-sort` case (Excel for Mac 16.115.2), sorting `A5:D10` ascending by A with no header left both group boxes and their move-and-size placement unchanged. One group straddled the top of the block; the other was wholly inside it. All six rows sorted intact.
- **Behavior change from X28:** Grouped drawings no longer follow their individual rows during the permutation. Sort holds the group's geometry and every member's sheet position, including when permuted row heights require different cell-relative anchors. Ungrouped drawings keep X28's placement behavior. A separate automatic row fit after the permutation still follows each group's anchor mode at its held position; X38 below describes when a collapsed group can recover. Save/reopen persists the resulting placement and undo/redo restores the corresponding workbook state.
- **Inferred, not measured:** Unchanged group bounds are consistent with unmoved members, but lookup by name failed and a swap within the same bounds cannot be ruled out. The probe used uniform row heights and did not measure permuted unequal heights, a post-sort fit that changes heights, horizontal sorts, other placement modes, or nested groups. GridCraft applies the same group policy to those permutations and treats any subsequent fit as a resize, using its existing X24 placement behavior. Excel did not write anchors or child offsets; the round-trip tests use synthetic GridCraft workbooks.
- **Scope (inferred):** The hold applies when either the outermost group's own box or the box around its members overlaps the visible sorted block. The gap between those two boxes does not count, and a block whose rows or columns are all collapsed has no visible area to overlap. A zero-size group axis counts at its start, including the near edge of the block but not the far edge. Nested groups and members follow their outermost group. Other groups follow line changes by their placement mode, such as when row heights travel with the sorted rows beside them. Since X48 a row sort leaves hidden rows in place and only reorders the heights of the rows showing, so the permutation keeps the block's height and moves nothing below it; only the automatic row fit after it can. Excel did not measure these cases.

## X38 — XLSX group projection

- XLSX import, collapsed-axis recovery after line sizing, and edited-group export share a DrawingML `a:xfrm` projection (ECMA-376 Part 1 §20.1.7.5). Source child coordinates retain the information that a zero-sized sheet axis loses. Nested transforms compose in each parent group's child units.
- Exact 90°, 180° and 270° group angles now affect member boxes even in noncollapsed groups. Other group angles keep the prior unturned geometry and import warning. This is spec-derived; Excel for Mac group layout and sizing are unmeasured. Content rotation and mirroring are not rendered by this change, and a quarter-turned group warns that its content is drawn unturned.
- **Superseded by X45 (decision a):** X38 treated the outermost worksheet anchor as the unturned frame. Nested groups already used the turned box for placement and their local unturned frame for projection.
- Collapse recovery needs the source transform tree to still describe the members; a member skipped on open (SmartArt, OLE) does not prevent it. When X34 holds every box in place, sort preserves collapse recovery only if the rows in the coincident span still occupy the same range. A sort never moves hidden or zero-height rows (X48), so a span whose rows all have no height always stays. A span holds a row that shows only when a marker offset runs past its cell (unhiding a span row moves the members anchored below it, which already ends recovery); if a sort moves such a row out of the span, recovery ends even when the row heights did not change. This also applies to subsequent sorts. When the original markers are no longer valid, sort retains only the coincident line pair and refreshes the transform snapshots: a later fit changes the collapsed extent by the change in distance between those lines, without reusing stale worksheet markers on export. Recovery ends when the resize changes the saved layout. This is a GridCraft choice; Excel for Mac is unmeasured.
- Untouched groups still write their original worksheet anchor fields and group/member transforms, including grouped members' own flips, which were previously dropped. Line resizing still applies the existing placement invalidation and anchor-mode rules; hide/unhide and chart `userShapes` ownership are unchanged.

## X47 — Direct formatting on protected sheets

Batch 5 `protect-format-rows` (Excel for Mac 16.115.2) verified the unprotected controls on `P`:
row 7 height 15 → 24 pt, row `7:7` fill white → yellow, and Locked off on `E7`. With only Format
Rows enabled, row 5 height changed from 15 to 30 pt, but fill on `5:5` stayed white and attempts
to set Locked on `5:5` or its blank cell `C5` were refused; both read back as unlocked. The
probe's encoded rule had predicted the fill would succeed. GridCraft's direct setters already
matched all four measured outcomes on the base: size and visibility use the relevant axis
permission, and direct fill, font and cell style commands require Format Cells regardless of
the range shape. The new tests pin that distinction and the two Locked refusals.

The column rule is documentation-derived, not live-measured: [Microsoft's protection options for
Mac](https://support.microsoft.com/en-us/excel/protect-a-worksheet-in-mac) distinguish column
width/visibility and row height/visibility from cell formatting. Microsoft lists [Default
Width](https://support.microsoft.com/en-us/excel/change-the-column-width-and-row-height#change-the-default-width-for-all-columns-on-a-worksheet-or-workbook)
as a column-sizing command on the same Home › Cells › Format menu. `home.defaultWidth` used to
bypass protection; it now requires Format Columns, like `home.columnWidth`, and refuses before
editing with the same message. The Standard Width dialog and its `HOD` key tip dispatch that
command, so they share the gate; undo and redo restore workbook snapshots without replaying it.

Batch 5 did not measure formatting locked versus unlocked cells with Format Cells enabled;
direct changes to Locked or Formula Hidden still refuse with that permission enabled. Data
outline commands, Clear Formats, Format Painter, and [X31](#x31--whole-row-autofill-carries-row-formatting)
and [X32](#x32--paste-special-all-and-insert-copied-cells-carry-line-formatting) transfers are
outside this direct-setter rule and unchanged. `protect-unlocked-destination` did not verify
formula transfer to `E2:E3`; it does not establish how Excel pastes protection or formatting
into unlocked cells.

## X48 — Sort leaves hidden rows and columns in place

- **Measured:** In the Batch 5 `x38-collapsed-sort-moves` case (Excel for Mac 16.115.2), requesting an ascending sort of `Data!A5:D10` by A with keys 3, 4, 6, 5, 1, 2 and rows 7:8 saved as `ht="0" customHeight="1"` without `hidden` gave 1, 2, 6, 5, 3, 4. The probe's full-range sort verifier rejected this order; the readback matches sorting only the four visible rows among their original positions, not a general rule about every way of hiding rows. The collapsed move-and-size group stayed at F7 at zero height and recovered to 30 pt after setting rows 7:8 to 15 pt each. The independently verified `x38-collapsed-sort-stays` case is consistent with this result.
- **Behaviour change:** GridCraft used to sort every line of the block, hidden ones included; row heights travelled with their rows while the hidden flag stayed with the position, so a zero-height row's height went with its key. Now a line on the sort axis that is hidden, or shown with no size (a row with zero height, a column with zero width), keeps its place with its cells, notes, links, formats, cell pictures and line settings; the lines showing are ranked by the keys and placed in the positions they held, ties in their old order. Undo restores the sheet. The group in the probe keeps its markers and grows back as Excel's did.
- **Visibility:** Sort uses the model's effective height or width: a hidden flag yields zero, a line without an explicit size inherits the default, and any positive effective size participates. Geometry conversion can round an imported custom height down to zero in the Mac profile; sorting that case was not measured.
- **Documented, not measured:** Microsoft's [Sort data in a range or table in Excel](https://support.microsoft.com/en-us/excel/sort-data-in-a-range-or-table-in-excel) says that row sorts don't move hidden rows and column sorts don't move hidden columns. Applying that rule to filter-hidden rows and extending it to zero-width columns are GridCraft choices, not Excel readbacks.
- **Not handled:** the same Microsoft page says that sorting rows in a worksheet outline sorts the level-1 groups so their detail rows stay together, even when those detail rows are hidden. GridCraft has no outline-aware sort: collapsed detail rows now stay in place while their shown summary rows are sorted.
- **X34 placement:** The row permutation conserves total block height. It does not push drawings below the block by moving a height into or out of a hidden row. Drawings beside the block can still follow changes in how unequal visible heights are distributed, and the separate automatic fit can still change heights.
- **X38 hold:** a hidden or zero-height row can no longer leave a held collapsed span, and the zero-height rows in a span can no longer be reordered. The span check and the lost-rows flag stay for the one case still reachable, a span that holds a row that shows because a marker offset runs past its cell, so neither was removed. What the sort dropped is keeping each destination's hidden flag when it moves a row's settings: both ends of a move are now shown rows.
- **Separate row fit:** After a non-identity permutation, automatic row fitting keeps the existing 200,000-cell body cutoff. Row sorts fit visible body rows, including those that kept their positions, but never excluded rows. Column sorts still fit the rows crossing the sort body; row visibility does not select which columns move. A sort that moves no visible line changes nothing and fits nothing, as before when the whole block was already in order; a block whose only disorder was among hidden lines used to be permuted and fitted, and now is left alone.

## X49 — Filter menu sorts the filter's own range

- **Before (reproduced on X48):** Filter-menu sort passed only the column to quick sort. Sorting the all-text `Name/Status` example with A1 active moved the header into the data; with `D1:E3` selected it sorted that other block. A table button had the same routing bug when the active cell was outside its table.
- **Now (doc-derived, unmeasured in Excel):** Ascending and Descending target the worksheet AutoFilter or table filter whose header button opened the menu. They sort by the clicked column, preserve the header and table totals, and leave filter-hidden rows in place (X48). The UI already knows the clicked header; it resolves the filter and calls the existing `data.sort` with an explicit range, `header: true`, and one key. The selection, undo/redo, and all other quick-sort callers keep their existing semantics.
- **Owning sheet (GridCraft choice):** The popup captures its document and worksheet when the header opens it, before the first draw. If a keyboard batch or a control command switches sheets, it closes rather than sorting or filtering the sheet now shown; this also covers Apply and Clear. The filter is resolved again on every frame, so a filter removed or resized while the popup is open is never sorted at its old range: a removed one makes Sort a no-op.
- **Evidence:** Microsoft's [AutoFilter.Sort](https://learn.microsoft.com/en-us/office/vba/api/excel.autofilter.sort) attaches sort columns and order to the AutoFilter, [ListObject.AutoFilter](https://learn.microsoft.com/en-us/office/vba/api/excel.listobject.autofilter) identifies the table's own filter, and [Sort data in a range or table in Excel](https://support.microsoft.com/en-us/excel/sort-data-in-a-range-or-table-in-excel) discusses headers and hidden lines. No Excel for Mac popup or object-model sort was measured for this lane.
- **NEEDS DECISION — saved sort metadata:** The model does not carry SpreadsheetML [`sortState`](https://learn.microsoft.com/en-us/dotnet/api/documentformat.openxml.spreadsheet.sortstate). A review probe at X49 read a package with `<sortState>` inside a worksheet `<autoFilter>`, at worksheet level and in a table part; the save wrote none of the three, with no warning. So no stale sort description is written after a menu sort, and none from the source file is kept. The sorted cells are saved normally; a metadata model and round-trip support for the filter's sort range, column and direction are out of scope. Verify Excel's emission for worksheet and table filters before implementing persistence.

## X50 — Filter menu Apply and Clear change only the owning filter

- **Before (reproduced on X49 `48e70e1e` through real popup clicks):** Apply and Clear sent only the column to `data.filterBy`, which always acted on the worksheet AutoFilter (`sh.autofilter`). With a worksheet AutoFilter over `A1:B4` and a table over `A8:B12`, the table's A8 button listed the worksheet filter's values (Ann, Ben, Cat), Apply filtered the worksheet range, and Clear cleared the worksheet filter's column A; with the table in other columns, Apply failed silently ("column outside the filter range"). On a sheet with no worksheet AutoFilter, merely opening a table's popup installed a worksheet AutoFilter over the whole table, totals row included, outside undo and without changing the revision. After that, a second table's button listed and filtered the first table; Data › Filter on a plain range elsewhere removed the stand-in filter instead of turning one on there; and undo of the first Apply left the stand-in behind, to disappear only with the unrelated step before it. A popup whose worksheet AutoFilter was removed while it was open turned a new filter on over the selection's region on Apply. The totals row itself was never hidden: the effective filter range already left it out.
- **Model (code):** a table's filter is its own: `Table::filter` (offset within the table → criterion), saved as the table part's `<autoFilter>` over `Table::autofilter_range` (header and data rows, no totals row) and read back into `Table::filter`. Slicers write it. A worksheet AutoFilter over the exact table is a proxy from older GridCraft versions that `Sheet::adopt_table_autofilter` folds into the table. No save-format or model change was needed.
- **Now (doc-derived, unmeasured in Excel):** `data.filterBy` on the active sheet accepts `table` as follows: omitted means legacy owner resolution (install a worksheet filter when needed, or follow its native table proxy); null or empty means only the existing worksheet AutoFilter; a name means that table's own filter. For a named table the column offset counts from the table and the criterion goes to its filter, adopting a legacy proxy first in the same undo step. The popup uses an explicit target for Apply and Clear, and lists values and criteria from the owning filter. Opening a popup does not change the workbook. The cell menu's Filter by Selected Cell's Value sends the table name when the selected cell is inside a table with visible filter buttons; outside those tables it keeps legacy routing.
- **Owning filter (GridCraft choice, extends X49):** besides its document and sheet, the popup records the table's run-time identity or the worksheet AutoFilter's exact range. If a rendered frame sees no filter or a different owner (including a changed worksheet range), the popup closes before Sort, Apply, Clear or Enter can act. Removing and recreating a worksheet filter at the identical range between frames counts as the same owner; this limit is not measured Excel behavior.
- **Evidence:** Microsoft's [Filter data in a range or table](https://support.microsoft.com/en-us/office/filter-data-in-a-range-or-table-01832226-31b5-4568-8806-38c37dcc180e) puts filter controls on a table's own headers, says the header row "won't be filtered", and has Clear Filter From remove a column's criterion from "a range or table"; [ListObject.AutoFilter](https://learn.microsoft.com/en-us/office/vba/api/excel.listobject.autofilter) gives a table its own AutoFilter, separate from [Worksheet.AutoFilter](https://learn.microsoft.com/en-us/office/vba/api/excel.worksheet.autofilter) (one per sheet, created by [Range.AutoFilter](https://learn.microsoft.com/en-us/office/vba/api/excel.range.autofilter)) whose [Range](https://learn.microsoft.com/en-us/office/vba/api/excel.autofilter.range) is the range it applies to. That each filter change is one undo step is a GridCraft choice. No Excel popup or object-model readback was measured for this lane.
- **Not changed:** Data › Clear (`data.clearFilter`, every filter on the sheet) and slicers are a different path. A popup filter on a slicer's column still doesn't update the slicer's selection, as before.
- **X51 MCP:** The `filter` tool forwards `table` to `data.filterBy` without collapsing explicit null into omission. A name targets the table; null or blank targets only an existing worksheet AutoFilter. `range` cannot be combined with `table`; calls that omit `table` keep their legacy behavior.

## X52 — Copy and cut marquee stays on its source sheet

- **Before (reproduced on X51 `96b79187`):** The marching-ants marquee drew on whichever sheet was active at the position the copy recorded. After copying or cutting on Sheet2, inserting a sheet before it put the marquee on the new sheet and none on Sheet2; deleting an earlier sheet or the source sheet put it on the sheet that took that position.
- **Now (GridCraft choice, unmeasured in Excel):** The marquee draws only on the source sheet, found by the same run-time sheet identity that X29's `Clipboard::check_cut_source` uses, wherever that sheet now is. A deleted source sheet shows no marquee. Copy and cut behave the same.
- **Not changed:** Clipboard lifetime and paste. Whether Excel ends copy mode when a sheet is inserted, deleted or moved is still unmeasured (see X29); the copy stays pending.

## X56 — Values read through external links

Measured on the public corpus, without opening or updating any linked file: 449 gating cells in 7 files whose formulas name another workbook (`[n]`), plus a scan of every public XLSX with an `externalLink` part (3,948 packages), comparing each formula's Excel cache with the link part's `sheetDataSet`.

- **Uncached cells of a failed linked sheet (`refreshError`).** Scalar reads show 0 in SpreadsheetBench 59932 and through a VLOOKUP hit in a public fuse workbook; 3,946 cells in 18 Enron workbooks converted from `.xls` show `#REF!`. The link parts do not distinguish the two cases. **GridCraft rule:** use the same saved-value mechanism as X13 (linked names and linked sheets without `sheetData`). Opening, Calculate Now and a full recalculation retain the saved value. Re-entering the formula or editing a precedent makes the missing cell read as `#REF!`. Calculate and CalculateFull have not been measured in Excel. A failed sheet that saved no cells still reads as `#REF!` (1,055 agreeing caches in 32 files). Block reads, such as `SUM([1]Failed!A1:B9)` and lookup key columns, are unchanged.
- **Approximate lookup over a whole linked column.** One public fuse VLOOKUP caches 9,800, from row 8 of an unsorted mixed-type column. The previous probe order reached row 3 (0); continuing below the midpoint after a backward fallback probe reaches row 8. The change affects local as well as linked legacy approximate lookups. The fuse cache supports the result, not the general probe order. The earlier POI `FormulaEvalTestData_Copy` cases G716, D872:E872 and D1472:F1472 still pass; they do not distinguish the two orders. The duplicate, no-match and synthetic mixed-type cases in the same test are compatibility assertions, not measurements of this fork in the search.
- **Not changed, explained residuals.**
  - One public fuse workbook has 200 cached `SUMIF` results over a linked workbook; GridCraft still returns `#VALUE!`. Microsoft documents that result for closed workbooks, and 12,016 cached cells across 36 public workbooks agree. The source being open when the differing results were saved (1,336 in 14 files) is an inference, not an observation.
  - The two Enron `P&LSum2001` files, 1 cell each: `=+B23-[12]Report!$AE$56` caches 0 where both operands are cached 2 ULP apart (6425091.5382533884 and 6425091.5382533865). GridCraft reads both correctly and gives 1.86e-9. Excel's near-equal subtraction rounds to 0. That is general arithmetic, not external links, and is left for an arithmetic lane.
  - `1803f231…` `'1213A 080212'!J191:K191` (`SUM(J174,#REF!,…)`, cache `#REF!`, GridCraft `#N/A`) was not an external reference and predated this lane. It matches its cache from the `21d2c18f` re-sync onwards, so after the re-sync the file is clean (lane `X56-resync`).
- **Excel probe, linked-cache lifecycle (not yet measured).** In a source workbook make `Data!A1=5`, leave `Data!B1` blank, and define a workbook name `Rate` referring to `=Data!$A$1+12`. In one destination workbook enter links to those two cells and to `Rate` while the source is open. Save both, close both, rename the source, then use `Workbook.UpdateLink` in a disposable destination copy to obtain a partially cached `refreshError` sheet if possible. Validate the saved copy: the failed sheet must have A1 saved and B1 omitted, the external `Rate` entry must have no readable definition, and both destination probes must still have saved outputs distinct from `#REF!`. If Excel does not emit those preconditions, record that result and use a synthetic saved XLSX variant with those preconditions for the lifecycle comparison. Open with `Workbooks.Open(UpdateLinks:=0)` in a fresh manual-calculation session. Read each destination cell's `.Value` and `.Text` after open, then after `Application.Calculate`, then after `Application.CalculateFull`. Record formulas, Excel version, saved values and link-part state using separate saved snapshots. A1 is the cached control. Repeat with formula re-entry and a precedent edit in fresh copies, not in the CalculateFull run.
- **Excel probe, bisection (not yet measured).** Use `Range.Value` to set a local key column to `1, 0, 2, blank, "skip", blank, "skip"` and a parallel result column to row numbers 1–7. Use `Range.Formula` to enter `=VLOOKUP(1,A1:B7,2,TRUE)`, `=LOOKUP(1,A1:A7,B1:B7)`, `=MATCH(1,A1:A7,1)` and HLOOKUP on the transposed table. Both orders start at position 4 and probe position 3 (2). The old order then probes 1 and returns row 1; the new order probes 2 then 3 and returns row 2. For an interior gap, use `2, 1, 2, blank, "skip", blank, "skip", 2, blank, "skip", blank, "skip", 0, blank, 0`: both probe 8 then 3; old probes 1 and misses, new probes 2 and hits. For a sorted control use `0, 1, 2` for the first three keys of the seven-entry case (both predict row 2). Repeat the seven-entry case as a link to a synthetic workbook while open and after reopening the destination with links disabled; add whole-column VLOOKUP separately. Read `.Value` and `.Text`, and record the exact formula, source state and Excel version. These are GridCraft predictions, not Excel measurements.
  - To separate probe order from unsorted input, also try numerically sorted compatible keys with separated duplicates: `0, 1, blank, 1, 2, blank, "skip", blank, "skip", blank, "skip"`. Both orders start at position 6 and fall back to 5; the old order then hits 2 and the new order hits 4. Run descending `MATCH` with `-1` for the needle and search mode, negating the numeric keys in each fixture; leave blanks and text unchanged.
- **`.xlsb` / `.xls`.** XLSB link parts (`BrtSupBookSrc`, sheet caches with their refresh flag) are converted to `externalLink` XML and read by the same code, so both changes apply. The `.xls` reader records `SupBook` and `ExternName` only. It doesn't read the `XCT`/`CRN` cache, and it refuses formulas into other workbooks, which keep their saved results. That gap remains.
- **Round trip.** The engine test compares the saved external-link XML payload byte for byte, then reopens the workbook and checks the cached results before and after formula re-entry.
- **Corpus result.** The selection is the 449-cell query plus every public file with an `externalLink` part: 6,634 files, including 3,000 guard files. Result before the `21d2c18f` re-sync: WORSE=0, BETTER=4, SAME=6,630, FIXED=3 (`0003fea7…` and both 59932 files), GUARD_REGRESSIONS=0. Gating cells went from 2,773 to 2,110. Of the 449 target cells, 202 remain, all explained above: 200 SUMIF cells and 2 subtraction cells. After the re-sync, against baseline `20261128T012030Z-21d2c18f-resync`, `1803f231…` is also fixed: 6,633 files, WORSE=0, BETTER=4, SAME=6,629, FIXED=4, GUARD_REGRESSIONS=0. Merged with Formula56 (`5cf3829a`), on the 680 non-clean baseline files plus 3,000 guard files: WORSE=0, BETTER=4, SAME=3,676, FIXED=4, GUARD_REGRESSIONS=0.

## X14b–X38 integration (`wip/integration-x38`)

**X15 lookup criteria, updated by X41 (Excel for Mac 16.115.2).** VLOOKUP and HLOOKUP over a readable local reference or an evaluated table array apply these checks after resolving the lookup value and table:
1. **Index expression error.** An index that evaluates to an error in the formula itself (computed `1/0`, literal `#NAME?`, an inner lookup's error) returns that error before the mode is coerced and before the search, whether the key is found or missed (A2/A3, A11/A12, A20/A21, A29/A30, A38/A39, A47/A48, A56/A57). The public Enron workbook `larry_may__21911__larryoptmodel.xlsx` (sheet `nymex`, e.g. H31) also caches `#DIV/0!` for `VLOOKUP($A31,skewtable,HLOOKUP(ROUND(I31-AO31,1),skewtable,2,FALSE),FALSE)`, where `$A31` is not in `skewtable`. Exception kept from X15, unmeasured: when the mode argument is itself an error value, the mode's error is returned.
2. **Mode.** A mode that cannot be coerced to a logical returns `#VALUE!` before the search or cell-read index validation (A46, A49–A55, A58–A63); an error-valued mode returns its error.
3. **Search.** A miss returns `#N/A` whatever an index read from a cell holds, including an error (A15–A18, A42–A45), and for any numeric index, including one out of range (A10, A13/A14, A37, A40/A41).
4. **Index, on a hit.** An error or nonnumeric text read from a cell returns `#REF!` (A6, A8/A9, A24, A26/A27, A33, A35/A36). Numeric text read from a cell is truncated like a numeric index (see the legacy lookup index probes below). An index below 1 returns `#VALUE!` (A5, A7, A23, A25, A32, A34) and one past the table `#REF!` (A4, A22, A31).

X41 changes against the published integration `4a40b886` (X38 order: mode, then any error index, then search, then index):
- An index expression error now beats an invalid non-error mode; before, the mode's `#VALUE!` won. Batch 5 measured literal `"x"`. A later legacy-array probe using a mode range with `FALSE`, `"x"`, and `TRUE` gave `20`, `#VALUE!`, and `20` with index `2`, and `#DIV/0!` throughout with index `1/0`.
- A miss took precedence over an error read from the index cell (`#N/A` instead of `#REF!`). On a hit the cell error still gave `#REF!`. The new order also gave `#N/A` on misses with a multi-area index for either table kind. On a hit, a reference table rejected the multi-area index; an evaluated table (array constant or multi-area table) lifted it. Batch 5 did not measure multi-area indexes; the legacy-array case was measured later (below).
- On a hit, numeric text in [0, 1) read from the index cell gave `#VALUE!` instead of `#REF!`. This covered `"0.9"` (the Batch 5 measurement) and equivalent spellings, such as `".9"`, `" 0.9"`, `"90%"`, `"0.5e0"`, and formula text `="0.9"`.
- Whole-number text (`"2"`, `"1.0"`, `" 2 "`, `"2e0"`), booleans, blanks, and numeric indexes were unchanged. Batch 5 did not measure these or fractional text outside [0, 1).

**Legacy lookup index edges (Excel for Mac 16.115.2, object-model measurement of a synthetic workbook).**
- A two-cell legacy array formula `VLOOKUP(2,{1,10;2,20},(D1,D2),FALSE)` with `D1=1`, `D2=2` now gives `#REF!` in both cells, not `2` and `20`. The local-reference hit still gives `#REF!`. Misses against either table still give `#N/A` throughout, including with index `(G3,G4)` holding `#DIV/0!` and `#N/A`.
- A hit with cell text `"-0.5"` now gives `#VALUE!` rather than `#REF!`; `"1.5"` now returns the first column (`2` in the fixture) rather than `#REF!`. The five subunit text controls above still give `#VALUE!`; `"2"` still returns `20` and `"1.0"` returns `2`. Truncation before the [documented lower](https://support.microsoft.com/en-us/excel/how-to-correct-a-value-error-in-the-vlookup-function) and [upper](https://support.microsoft.com/en-us/excel/functions/vlookup-function) bounds fits both results.
- **[Inference]** GridCraft applies the rejection on legacy array hits to HLOOKUP and to other evaluated table expressions. It rejects any index that resolves to multiple areas, including a defined name or `CHOOSE` result that returns a union, or a 3-D reference spanning sheets. In a GridCraft probe, a legacy array VLOOKUP with a 3-D index whose first sheet held `2` and whose second sheet had a blank changed from `20, #VALUE!` to `#REF!, #REF!`. A single range, a spill reference, or a name for one range keeps its array lifting. Multi-area index handling in dynamic-array formulas and legacy formulas without a fixed array extent was not measured in Excel and is unchanged in GridCraft.
- **[Inference]** GridCraft also truncates other fractional numeric text read from a cell by local VLOOKUP/HLOOKUP, including with evaluated tables. It uses the ordinary number parser: `"1.5e0"` and `"$1.50"` select column 1 in VLOOKUP, and `"(1)"` gives `#VALUE!`. Linked-table, direct-text, and numeric coercion rules are unchanged.

**X20 external names.** Direct references to linked tables (including `INDEX` over one) do not use the X41 local path and are unchanged from `4a40b886`: they keep the index-first order with X15's linked argument coercion, so text `"0.9"` read from the index cell is still `#REF!`. A failed, empty cache returns `#N/A` for a `#REF!` index only when the mode is valid or omitted. Batch 5 did not measure linked tables, including precedence or the text-index result for readable caches.

**Residual: `COUNTIF` over a whole column in an Excel 97 cache.** EUSES `TRAMP.xls` (sheet `Unknown Data Entry`, C9:M9) caches 6, 11, 10, 12, 0 and 0 for `=COUNTIF(ThresholdCalc!A:A,"<> 9999")-1`; GridCraft gives 1048531 and similar. ThresholdCalc's columns are filled through row 51 and empty below. The cache was written by Excel 97 (producer 8.0), which counted only the used cells. That conflicts with X15's Excel 365 probe, where `COUNTIF($G:$G,"<>23")` counts the blanks of the whole column. GridCraft follows current Excel. X60 (below) showed the Compatibility Mode extent can't explain the cache either: on 65,536 rows X15's rule gives 7 + (65,536 − 51) − 1 = 65,491 for C9, not 6. So X60 leaves the whole-column extent at the XLSX grid's size and these six cells stay an explained residual. The current-Excel value for this file after a full recalculation is unmeasured (X60, "Unmeasured in Excel").

## X45 — The root anchor of a quarter-turned XLSX group is its on-screen box

- **Measured:** Excel for Mac 16.115.2, Batch 5 cases `x38-turned-{90,270}-{frame,turned}`. In each case row 4 changed from 25 pt to 50 pt, with move-and-size placement and the same marker cells. The group's frame readbacks below are `(Left, Top, Width, Height)` in points; both rotations gave the same values.

| Cases | Marker cells | On-screen box, initial → resized | Excel frame, initial → resized |
|---|---|---|---|
| `x38-turned-90-frame`, `x38-turned-270-frame` | B3:F7 | `(53, 30, 212, 100)` → `(53, 30, 212, 125)` | `(109, -26, 100, 212)` → `(96.5, -13.5, 125, 212)` |
| `x38-turned-90-turned`, `x38-turned-270-turned` | B3:D11 | `(53, 30, 106, 200)` → `(53, 30, 106, 225)` | `(6, 77, 200, 106)` → `(-6.5, 89.5, 225, 106)` |

- **Behavior change:** At exactly 90° and 270° the outermost group's worksheet anchor is the turned box, not the frame. Swap its dimensions about its centre to project the child transforms from the unturned frame. Row and column sizing carry members in sheet axes; moves and X34's sort hold use the same turned box, and subsequent row fit sizes that box. Recomputed saves write on-screen worksheet markers and use the unturned frame for the group transform and inverse projection. Untouched source markers and transforms are still reused.
- **Measured versus extrapolated:** only the open-time frame and a row height edit inside the anchor are measured (above). Column width edits, moves and sorts of a quarter-turned group use the same on-screen box mapped in sheet axes; that is a consistent extrapolation of the row result (the frame is always the anchor swapped about its centre), not a measurement. Equivalent stored angles (`-5400000`, `27000000`, …) are normalized before the 90°/270° test.
- **Unmeasured:** Excel-written markers and transforms (no saves); quarter-turned moves, column edits, sorts, nested variants and non-quarter angles. The measured frame at open matches the anchor-derived box, not the source root `off`/`ext` (for B3:F7, `(109, -26, 100, 212)` pt rather than `(0, 0, 200, 100)` pt). This does not establish how Excel handles those fields in other workbooks. GridCraft's inherited export rule keeps the file's `ext`/`chExt` scale; after a resize `off` is the new frame origin but `ext` retains the file scale. Nested local transforms, ungrouped shapes/pictures, content rendering, hide/unhide and the X38(c) collapsed-span rule are unchanged. The sort edit in Batch 5's `x38-collapsed-sort-moves` errored, so it does not measure Excel's behavior for a displaced collapsed span.
- **Compatibility:** this reverses X38 decision (a) for saved files too. A workbook written by an integration build with X38's convention (root anchor = unturned frame) now opens with that anchor read as the on-screen box, so its members swap proportions. X38 never reached a release (v0.9.0 has no group-turn layout), and no file marker distinguishes those workbooks from Excel's, so no migration is attempted.
- **Corpus coverage:** the scan found no quarter-turned groups at any depth among the readable files in 49,653 public OOXML workbooks (24 unreadable). The lane eval and drawing audit did not exercise the changed behavior.

## X60 — `.xls` names on the Compatibility Mode grid

Excel opens an Excel 97-2003 workbook in Compatibility Mode, on its 65,536 × 256 grid ([Use Excel with earlier versions of Excel](https://support.microsoft.com/en-us/excel/use-excel-with-earlier-versions-of-excel)). A defined name's relative reference is an offset from the cell that uses the name, and [MS-XLS] [RgceLocRel](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-xls/2db37ba7-32f3-4395-88fe-6646034a5358) wraps it on that grid. GridCraft keeps the modern workbook grid and applies BIFF8 wrap only to imported relative names.

- **Rule.** The `.xls` importer marks every name with a relative part `legacy_grid` (`DefinedName`, saved in GridCraft JSON, never in XLSX). Calc wraps a marked name's relative parts modulo 65,536 rows and 256 columns from the cell using it, even from a cell past row 65,536 or column IV; `$` parts are left alone. The workbook grid, whole-row and whole-column extents, OFFSET/INDEX bounds and X15's blank counting are unchanged, and so is every name read from XLSX or defined in GridCraft.
- **Edits (unmeasured in Excel).** Inserting or deleting rows and columns keeps relative residues as offsets; absolute parts move and are deleted as on ordinary names. A block move or cell shift leaves mixed references in a legacy name alone because it cannot identify a fixed two-dimensional source for the relative part. Sheet copy and rename preserve the marker; replacing the definition clears it.
- **Save as `.xlsx`.** Marked names are written with the shortest signed offset on the modern grid, negative on a tie. The live definitions are unchanged. Excel's own conversion is unmeasured; this is a selected policy, not Excel parity. The first save warning lists caller examples where targets differ and names whose targets could not be verified (including dynamic `INDIRECT` and modeled uses without one known origin). A literal `INDIRECT` must resolve to a marked name to trigger the dynamic warning. The CLI and save commands expose the same report.
- **`gridcraft-cli check` round trip.** Only the expected input definition of a marked name is projected into the XLSX grid. The reopened definition is compared as read; changed formulas and missing names remain differences.
- **Corpus.** Corrects 2,264 cached-cell mismatches across two public workbooks. This does not depend on suppressing calc differences in the checker.
- **Names spelled like XLSX cells.** The imported formula still reads the cell, and the definition is saved as spelled; there is no rebinding or export rename. For an unqualified operand outside the BIFF8 grid with a matching definition, the ambiguity scan can flag a possible legacy name use. This is only a spelling heuristic; it does not identify a BIFF8 binding.
- **Unproven scope.** XLS import and XLSX save report marked or cell-shaped spellings defined at multiple scopes, and unqualified uses with a matching local on another sheet but no visible definition. On save, the unresolved-use notice is limited to names marked for the legacy grid or spellings that look like cells. A cell-shaped spelling does not establish where a name came from. An ordinary unmarked, non-cell-shaped local name used from another sheet remains `#NAME?` and gets no save notice. For an absolute `.xls` local-only name with a non-cell-shaped spelling, the notice appears at import but not on a later save. The notice lists the scopes and possible consuming cells and appears before the generic import/save notices. Neither operation recovers the original BIFF name index or binds an unresolved use to another sheet. Shared formulas still arrive from BIFF as per-cell A1 text. The TRAMP residual is unchanged.
- **Tests.** `crates/xlsx/src/tests/xls_tests.rs` builds BIFF8 workbooks in code to check relative residues, converted offsets, and open/save notices for scoped and cell-shaped names. Synthetic model tests cover LET/LAMBDA, shared and array formulas, quoted sheets, `INDIRECT`, and a caller without a known origin. Engine tests `legacy_grid_names_through_edits_and_save` and `scoped_legacy_names_recalculate_sheet_first_after_reopen` distinguish preserved file caches from fresh calculation; `a_legacy_grid_local_name_stays_on_the_legacy_grid_in_a_copy` checks that a sheet copy and a rename of the copy keep a local name on the legacy grid. The CLI round-trip test checks exact saved coordinates for both marked and unmarked names and detects changed and lost definitions.
- **Unmeasured in Excel.** Rows.Count in Compatibility Mode, the TRAMP result after full recalculation, and Excel's Convert/Save As output for relative and cell-shaped names remain unmeasured.

## Integration X51 (`wip/integration-x51`)

Base: published integration `4a40b8867755e6f2541f6e9f2ec45dda2f6f25f0`. Each lane was merged with `git merge --no-ff` after checking that its ref equaled the published SHA. X41–X48 are siblings on the base; X49–X51 stack on X48; X52 and X53 are siblings on X51.

| Merge | Lane head | Conflicts and resolution |
|---|---|---|
| X41 lookup argument order | `b4a5d472` | None. |
| X42 LAMBDA name calls | `5c39502c` | None. |
| X43 sheet-copy numbering | `0a481f76` | None. |
| X44 row-paste outline | `10cbe249` | None. |
| X45 turned group anchor | `97e6fddb` | None. |
| X46 bare structured-reference entry | `757fbf2b` | `crates/engine/src/cmd/edit/cell.rs`: both lanes changed the typed-formula line. Kept X42's sheet-aware `name_call_case(…, sheet)` together with X46's `BareTableRefs` bind-or-refuse match. |
| X47 protected line formatting | `68fab507` | `docs/cli.md`: X43's `sheet.move` copy paragraph and X47's protection paragraph were added at the same place. Kept both. |
| X48 sort hidden lines | `7b1afb79` | `crates/engine/src/io/tests.rs`: in the collapsed-group sort test, kept X45's member assertion (`r.h > 0.0`, the turned box) and X48's list of checked workbooks (no `sorted`, because the sort now holds the group). `INTEGRATION_NOTES.md` X38 section: kept X45's "Superseded by X45" bullet in place of the old frame bullet, and X48's updated collapse-recovery bullet. The X47 and X48 sections follow in merge order. |
| X49 filter-menu sort | `48e70e1e` | None. |
| X50 filter-menu apply | `4510ba8d` | None. |
| X51 MCP filter table | `96b79187` | None. |
| X52 copy marquee sheet | `5acf076e` | None. |
| X53 filter value undo | `2f980e2b` | None. |

All 13 merge commits have the published lane head as their second parent. The resolutions above retain both sides' applicable changes. X50 supersedes X49's popup implementation while preserving its sort routing; X53 adds undo coverage for the cell context-menu filter without changing the header popup, and updates X50's `context_filter_by_value_targets_the_table_not_the_worksheet` to match. X52's copy marquee is independent of those filter paths. After the merges, every line each lane added and the body of each of the 116 tests the lanes added or changed were compared with the published lane heads. The only differences were the X45/X48 test combined in the X48 row above, X53's update to that X50 test, and X50's replacement of X49's popup lines.

- **X44 × X48 (fix).** A row sort moves a shown row's whole line record (X48). A source row without a record used to clear only the destination's size, so the destination kept its outline level, collapsed-summary marker and line style. After an X44 paste marks a summary row, a sort that moves that row left a copy of the marker behind on the row that took its place. Now a recordless source row also resets the destination line (`crates/engine/src/cmd/data/sort.rs`), as X48 describes: "the moved line's settings replace the destination's". Test: `row_paste_outline::sort_after_whole_row_paste_keeps_hidden_detail_and_moves_the_summary_line`. The sort still has no outline awareness (X48 "Not handled"), so the marker moves with its row away from the hidden group.
- **Row record coverage.** Under GridCraft's X48 rule, the style, thick-edge flags, custom height and XLSX bare-row marker travel with the source record rather than staying at its old index. A recordless source does not duplicate these settings. `row_sort_replaces_each_moved_line_record_including_absence` checks both directions, a hidden row, the header and the row just below the sort. X48's Excel readback establishes the visible-row permutation and group recovery in its fixture, not the treatment of those individual metadata fields.
- **X45 × X48/X34/X38.** X48's collapsed-group sort tests use a 270° group. With X45 they pass with the root anchor as the turned box: members have height after the fit, and the hold, span check and recovery behave as X48 states. No code change.
- **X44 × X47.** X44 gates its outline and marker writes on Format Rows or Format Columns, as whole-line paste already gated line formats (except the marker-only write X65 measured); X47 gates direct sizing, including Default Width, on the same permissions. Under Format Rows only, a direct whole-row fill is refused (X47, measured). A whole-row paste still carries the source row's line style and outline level (X25/X44; X47 leaves transfers outside its direct-setter rule). Pinned by `protected_format_rows_refuses_direct_row_fill_but_whole_row_paste_carries_line_format`. Whether Excel lets a whole-row paste change fill under Format Rows only is unmeasured.
- **X41 × X42.** An index computed by a `_xludf.` call is an index expression, like the unprefixed call of the same LAMBDA, so X41's order applies to it: its error beats a missed key and invalid mode text. Pinned by calc `name_bound_lookup_index_takes_the_x41_expression_order`.
- **X42 × X46.** Typed entry applies both rules to one formula. `=_xludf.vstack([@Qty])` in a table takes the casing of the sheet-level name and binds to that table; outside every table it is refused. Pinned by `typed_name_call_with_a_bare_structured_ref_binds_or_is_refused`.

## Re-sync with integrated @ b99b4d5d

Parents: `c35907d9cb18ca95f352ca123194a645f2adb562` (parity), then `b99b4d5d5c0c7cc0938843bbb03ca3bdb619937b` (integrated). Merge base: `2e8dc12384775b61675a918863c79a632773e9cc`.

### Calculation, model, and CLI

| Overlap | Resolution and evidence |
|---|---|
| `Cargo.toml`, `Cargo.lock`, `crates/xlsx/src/ods.rs` | Adopted the integrated `craft-libs` revision and indexed ZIP API. Retained the X02 ODS/FODS reader: the manifest entry on the integrated side was inherited and the merged reader does not use it. |
| `crates/model/src/{cell,workbook,sheet,lib,preserved,features}.rs` | Kept compact shared formula storage, canonical edit text and imported presentation spelling separately. Scoped LAMBDA spelling rewrites a shared master once per sheet without materializing follower ASTs. Kept sheet geometry, typed pivot index errors, and lane metadata. |
| `crates/formula/src/printer.rs` | Combined table qualifier elision with printing shifted references. An off-grid reference prints `#REF!`; intersection operands still retry with a table qualifier if eliding it would make them ambiguous. |
| `crates/calc/src/{eval.rs,eval/special.rs,recalc/pass_host.rs}` | Kept shifted evaluation and precedent collection, per-pass memoization of pivot index failures, linked-sheet missing/opaque handling, and legacy one-cell reads. Qualified external references use shifted coordinates and report opaque or missing data rather than inventing a value. The shared built-in registry remains the source of canonical function names. |
| `crates/calc/src/eval/{array,call,sumproduct}.rs` | Retained integrated arithmetic error order and dereferencing of blank `IF` branches. Kept parity unary-plus value identity in both ordinary and fused evaluation, and transition-sheet coercion in the generic evaluator; the fused `SUMPRODUCT` path is used only on ordinary sheets. |
| `crates/functions/src/{math/criteria,text,financial/tvm}.rs`, `crates/core/src/lib.rs` | Combined numeric *IF indexes with written-shape, trailing-blank, and target-stride rules. Retained nonallocating concatenation and the integrated UTF-16 limits: `CONCAT`/`TEXTJOIN` overflow is `#CALC!`; `&`/`CONCATENATE` truncate. Kept the integrated IRR/XIRR solver and separate XIRR/XNPV input rules, including zero cash flows for blank XIRR entries. |
| `apps/gridcraft-cli/src/check/{calc,taint,foreign,fidelity}.rs` | Retained the parity producer-specific oracle, locale and legacy retries, and per-cell grades. Borrowed shared ASTs in hot scans; foreign sheet checks honor off-grid shifts. Fidelity compares canonical formulas; identical templates may skip printing only with identical shifts. The formula bar and mismatch diagnostics retain presentation spelling. |
| `apps/gridcraft-cli/src/check/{package,rels,producer,source}.rs` | Used the indexed ZIP reader so package validation checks every entry and owner-tree traversal follows every reachable relationship entry, even when decoded filenames coincide. Retained the reachable-relationship budget and inconclusive results on exhausted budgets. Avoided a second, package-wide relationship audit that would count orphaned parts as losses. |

The integrated IRR solver removes the parity-only fallback number for the `T1` flows in `an_older_excel_s_irr_gives_up_only_where_a_cache_shows_it`. Both the integrated parent and the re-sync return `#NUM!`, matching Excel 16.115. The fixture still runs under Excel 2007, 2003, and 2002 stamps and now asserts no mismatch at `T1`; the remaining legacy and trusted classifications are unchanged.

Retired and adjusted CLI and function tests:

- Integrated `check::package::tests::relationship_parts_count_against_the_decompression_budget` tested the package-wide `relationship_kinds` audit using orphaned relationship parts. That audit was retired. `check::rels::tests::relationship_parts_count_against_the_decompression_budget` verifies the aggregate decompression limit for reachable relationship parts: each fits the per-part allowance, but the check stops if they exceed its budget together. Orphaned parts are outside the owner-tree audit.
- Integrated `check::package::tests::relationship_kinds_read_parts_with_the_same_decoded_name` now runs through `relationship_tree` and `lost_relationships`. Both same-name rels entries are still read, and losing either one's relationship is reported.
- Foreign-sheet shifts: `a_shared_formula_reads_a_missing_sheet_only_where_its_shift_stays_on_the_grid` checks that a shared follower whose missing-sheet reference moves off the grid (`#REF!`) gets no `missingSheet` reason, and that an on-grid follower still gets one.
- Parity `financial::tests::cash_flows` widens its XIRR tolerance from 1e-9 to 1e-8 for the integrated solver. That solver returns a bisection midpoint about 1e-8 from the exact rate, as the integrated tests already state.

### Engine and UI conflict resolutions

- `a_table_rename_moves_a_pivot_source_a_defined_name_shadows`: seeds a malformed imported name collision, then still checks that the pivot source follows the table rename.
- `renaming_a_defined_name_leaves_a_table_source_on_its_table`: seeds the collision directly, then still checks that the pivot source stays on the table.
- `table_rename_keeps_a_workbook_name_reading_a_same_named_name`: seeds the collision directly without bypassing the actual rename being tested.
- `chart_series_names_follow_names_but_not_labels`: seeds a sheet-scoped collision directly, keeping the chart series/label assertions; public name commands still enforce X17 and X27.
- `table_rename_renames_every_reference`: retains the other reference assertions while keeping X22's conditional-format rewrite gated pending an Excel measurement.
- `fit_row_height_uses_stored_width_for_hidden_columns`: compares with a one-line wrapped control under the same geometry profile; still detects ignoring the hidden column's stored width.
- `slicer_criteria_outside_the_sheet_filters_columns_are_still_applied`: checks that the native table slicer hides rows through Reapply and Clear, while a separate worksheet filter offers its independent choices.
- `a_header_only_tables_popup_has_no_value_choices`: checks that the native table popup shows no blank or value choices and creates no worksheet AutoFilter.

The worksheet filter command uses the integrated rules for creating a filter at or across a table. When a headered table has its buttons off and there is no worksheet AutoFilter, the cell context menu enables the buttons and applies the criterion to the named table in one undoable action. Tests for overlapping filters now seed the imported state:

- `totals_toggle_leaves_worksheet_filter_over_headerless_table_unchanged`: seeds the overlapping worksheet filter before toggling totals on the headerless table.
- `context_filter_by_value_with_buttons_off_undoes_and_redoes_as_one_step`: seeds the optional overlapping worksheet filter while retaining the single-step undo/redo assertions.
- `worksheet_popup_applies_only_to_the_worksheet_filter`: seeds an overlapping worksheet filter and verifies Apply leaves the native slicer criteria alone.
- `worksheet_popup_clears_only_the_worksheet_filter`: exercises Clear against the same imported overlap and verifies the native slicer criteria still apply.

Vertical ruler ticks and margin dragging use the page-height-to-paper-height conversion, matching the integrated row geometry rather than reusing the horizontal scale. `header_and_footer_margins_are_dragged_on_the_vertical_ruler` passes unchanged. `vertical_ruler_ticks_follow_the_page_height` checks the painted position of the 4.5-inch tick at 50% zoom; it fails with the integrated ruler's fixed vertical scale and passes with the axis-specific conversion. The parity parent uses the same row and column scale and did not have this offset.

Both window-close tests now follow the integrated macOS platform quit in craft-libs `runtime::windows::logic`: AppKit terminates the application as a Touch Bar crash workaround while egui receives `CancelClose`. The tests require that an allowed close have no remaining prompt, editor draft or dirty workbook on macOS, and that no cancel command be sent elsewhere. The unsaved-workbook prompt assertions are unchanged.

Reopening a workbook with table slicers no longer reports the regenerated sheet and workbook lists as lost, so a false warning modal no longer captures the object drag tests' pointer events. Both oversized imported-object drag tests pass unchanged. The two XLSX table-slicer regressions check that the slicer survives two saves, and that unknown or extra content, empty lists and dangling IDs still warn. A referenced part that exists but cannot be parsed may still lack a slicer-specific warning if there is no drawing frame.

`cargo test --workspace --no-fail-fast` finished with 5,653 passed, 5 ignored and 3 failed. All three failures reproduce on both parents with the optional font input unset:

| Test | Parity `c35907d9` | Integrated `b99b4d5d` | Re-sync |
| --- | --- | --- | --- |
| `caret_after_typing_arabic_is_drawn_at_its_left_end` | `arabic_editing.rs:70`, caret x=10 in span 0..26.875 | `arabic_editing.rs:73`, same caret and span | `arabic_editing.rs:73`, same caret and span |
| `interaction::column_autocomplete_folds_case_beyond_ascii` | `epaint/src/text/fonts.rs:846`, missing U+1E9E | `epaint/src/text/fonts.rs:893`, missing U+1E9E | `epaint/src/text/fonts.rs:893`, missing U+1E9E |
| `interaction::language_switch_renders_the_ribbon_and_persists` | `epaint/src/text/fonts.rs:846`, missing U+1EBB | `epaint/src/text/fonts.rs:893`, missing U+1EF1 | `epaint/src/text/fonts.rs:893`, missing U+1EF1 |

With `craft-fonts` at `b076417b5880bd4154bd22f00695b1d28c6bea83`, both glyph tests pass on the re-sync and on both parents. The Arabic caret test remains an inherited failure, unchanged and not excluded. The reruns used the documented checkout as `CRAFT_FONTS_DIR`:

```sh
export CRAFT_FONTS_DIR="$(realpath "$craft_fonts_checkout")" CRAFT_FONTS_REQUIRED=1
cargo test -p gridcraft-ui-egui --test arabic_editing caret_after_typing_arabic_is_drawn_at_its_left_end
cargo test -p gridcraft-ui-egui --test it interaction::column_autocomplete_folds_case_beyond_ascii
cargo test -p gridcraft-ui-egui --test it interaction::language_switch_renders_the_ribbon_and_persists
```

**Arabic caret geometry bug (epaint `b9770908`).** When shaping emits fewer glyphs than characters, `emit_continuation_glyphs` fills in the missing character slots with invisible, zero-advance glyphs at the post-advance pen. Visual reordering moves those slots with the advancing glyph, preserving that offset. In a right-to-left cluster this puts the continuation at the cluster's right edge, although the logical end belongs at its left edge. `Row::x_offset` uses the glyph's `max_x()` for its right edge and `pos.x` for the left edge of a final right-to-left glyph. Those are the same coordinate for a zero-advance glyph. `Row::x_ranges` also skips zero-advance glyphs, so selecting only a continuation does not paint a highlight.

The recorded x=10 in the `بسم الله` regression is consistent with this bug. A separate HarfBuzz probe of that string shaped the final `الله` as one glyph with the Arial, Tahoma and SF Arabic faces sampled. Its right edge was near x=10 when scaled to the recorded span. The probe did not establish which face the editor selected or what epaint's HarfRust shaper emitted in the failing run.

Lam–alef illustrates why moving the final continuation alone is not sufficient: when a font shapes `لا` as one glyph, the two letters are still separate graphemes. There are three logical caret boundaries. Moving the continuation from the right edge to the left edge would fix the logical end, but would put the middle caret at the same x and still leave a selection of just the second grapheme without a highlight. The public `Glyph` has a character, a bidi level and glyph geometry, not a shaping-cluster range. Zero advance alone cannot distinguish a ligature continuation from a combining mark or a bidi control. An editor-side adjustment would have to guess that distinction; neither the in-cell editor nor the formula bar does that.

**Standalone epaint repro outline (no GridCraft or egui widget):** At `b9770908`, use `Fonts::with_pixels_per_point` and `FontsView::layout_no_wrap` to lay out `لا` with an Arabic face that shapes it into a single advancing glyph. In a separate HarfBuzz probe, the Arial, Tahoma, SF Arabic and Geeza Pro faces sampled produced one glyph, while the pinned craft-fonts Noto Sans Arabic face produced two. These are font candidates, not HarfRust results. Check that epaint's first row has two logical slots, with positive advance for lam and zero advance and no ink for alef. A face that does not meet this precondition does not exercise the bug. Then:

1. Read `x_offset(CharIndex(0))`, `x_offset(CharIndex(1))` and `x_offset(CharIndex(2))`. Assert they strictly decrease, and that the last equals the left edge of the advancing glyph. On the pinned geometry, the middle and end coincide exactly at the continuation's `pos.x`, near the advancing glyph's `max_x()` (the start offset, which can differ by pixel rounding).
2. Assert `x_ranges(CharIndex(1)..CharIndex(2))` covers the part of the cluster between the middle and end caret stops, with nonzero width. The pinned implementation returns no range for that selection.

Evaluate both assertions independently so the caret failure does not hide the missing highlight.

Fix this upstream while the shaper's source ranges are available: retain the logical range of each shaped cluster and split its existing advance across the graphemes for caret and hit-test geometry, in the cluster's resolved direction. Use the same edges for selection, including a grapheme represented only by a zero-advance glyph slot. A combining mark inside a grapheme should not create a new stop, and bidi controls should not acquire visible width. Leave positions and advances used to draw the glyph mesh unchanged. Clear the inherited-failure disposition when the dependency pin includes an upstream fix and the unchanged editor regression passes.

`cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo xtask layers` (18 crates) and `cargo xtask wasm` (13 crates) passed.

### XLSX chart annotations, drawing links, and external pivots

Chart `userShapes` still import as editable worksheet mirrors. For an unchanged chart, the integrated chart-preservation path writes the annotation part once and suppresses its worksheet mirrors in the saved drawing. Editing a mirrored object or deleting its chart writes the remaining mirrors as worksheet objects without a stale annotation part. This replaces the separate parity annotation snapshot.

Fixed an inherited integrated-branch data-loss bug: a structurally rejected chart snapshot suppressed worksheet mirrors and skipped the annotation graft. One per-chart save decision now drives both writers. A chart regenerated without a model edit gets the intact original annotation part if its mirrors are unchanged; otherwise its surviving mirrors are written on the sheet. Model edits still regenerate the chart without grafting its annotations.

The three chart regressions from `29888522` remain: `chart_shapes_part_goes_back_with_its_chart` checks one saved copy of the annotations; `chart_shapes_become_sheet_shapes_once_the_chart_is_gone` checks the fallback after deletion; `edited_chart_shapes_are_written_as_they_show` checks the fallback after editing. Kept chart and drawing companion IDs are reserved, so replacements cannot inherit the deleted objects' annotations.

`an_svg_companion_goes_under_its_own_picture_beside_a_control_stand_in` verifies that an earlier control stand-in relationship does not shift the SVG companion to the wrong picture. The writer uses the relationship ID assigned to the emitted picture.

`a_new_chart_cannot_take_a_deleted_charts_annotation_part` and `an_equal_replacement_annotation_is_written_as_a_sheet_image` verify replacements do not take over an annotation part or disappear into one. `free_object_ids_skip_deleted_drawing_companion_objects` covers reserved IDs even after the original object is no longer on the sheet; the same reservation applies to pictures with SVG companions.

The integrated representation of external-workbook pivots replaces the parity external-pivot snapshot, so a pivot part has only one preservation owner. The separate defined-name pivot-source path remains.

Retired `pivot_cache_keeps_its_link_to_another_workbook` and `an_edited_external_pivot_is_not_rebuilt_over_a_local_sheet` when adopting the single external-pivot owner from `8732325b`. `pivot_tables_on_another_workbook_survive_a_save` covers both the `r:id` defined-name and aliased `link:id` range cases over two saves; `an_edited_pivot_on_another_workbook_is_not_rebuilt_over_a_same_named_local_sheet` keeps the unchanged external cache, records, link and report topology while saving changes to the local sheet of the same name. `pivot_tables_sharing_a_cache_on_another_workbook_keep_one_cache` checks sharing without duplicate cache registrations.

An external PivotTable cache can name another workbook through `xlExternalLinkPath/xlPathMissing` without an `externalLink` part. `pivot_tables_on_a_missing_path_workbook_survive_a_save` verifies that two report sheets keep one shared cache, its records and its original external relationship over two saves. The missing-path marker does not make a same-named local table the source.

The pivot-source check recognizes `externalLinkPath`, `xlPathMissing`, `xlStartup`, `xlAlternateStartup`, and `xlLibrary` rather than the parity parent's any-external rule. A scan of 49,631 public OOXML files found 87 referenced `externalLinkPath` relationships and 11 `xlPathMissing` relationships, all external, and no other type. Save As rebasing still applies only to `externalLinkPath`.

The named XLSX writer still returns bytes and a `WriteReport`. Save and Save As display its warnings from `file.save`; host save and browser download display them after delivery from `file.saveBytes`. Path-based saves also retain the integrated rebase of relative external workbook links for the destination directory.

The drawing-object hyperlink regressions from `29888522` remain independent of chart annotations and are retained:

- `picture_and_shape_hyperlinks_survive_a_round_trip`
- `a_deleted_picture_takes_its_hyperlink_with_it`
- `a_new_object_never_gets_a_deleted_objects_hyperlink`
- `edited_objects_keep_their_hyperlinks_and_undo_restores_a_deleted_ones`
- `a_place_link_in_external_mode_is_checked_too`
- `a_link_to_a_sheets_name_needs_that_sheets_name`
- `a_click_link_survives_a_hover_link_without_its_relationship`
- `a_link_to_a_renamed_sheet_is_left_out`
- `grouped_links_and_click_and_hover_go_back_on_their_own`

### Bounded worksheet ZIP recovery

For XLSX worksheet reads, a directory size above the 512 MiB part limit or the remaining 1 GiB package budget is refused before inflation. Both parents run these checks in `craft-opc`'s `crates/opc/src/read.rs:282–288` (`a20dfd16` and `8fa4db64`). Decode stops at the first byte over the smaller limit and fails the open. A decoder error that stays within both limits (bad CRC, invalid deflate, or a mismatch with the directory size) charges the bytes actually inflated and leaves a worksheet warning.

Both parents spend the remaining package budget on the first such worksheet error (`LazyPackage::read_limited`), so a second nonempty worksheet is refused. Recovering multiple damaged worksheets within the limits intentionally extends the one-sheet recovery already present in both parents. Excel's behavior for these damaged files is unmeasured.

`ZipParts::read_required` reads indexed raw ZIP entries. Stored parts are counted directly; for deflated parts, flate2 retains and counts bytes produced even if decompression fails. CRC is checked separately after enforcing the output cap. A zero declaration does not bypass the cap if a required part has compressed data. Optional reads still charge their attempted allowance on failure.

`a_required_part_is_too_large_only_when_its_output_passes_the_limit` distinguishes a bad checksum at the cap from a decode one byte over it, including a zero declaration. `a_required_part_pays_for_what_it_inflated_and_stops_at_the_limits` checks exact charges and declared-size refusals. `damaged_worksheet_entries_recover_within_the_limits` verifies two worksheet warnings, core property retention across a save, and fatal handling of an oversized worksheet. `zip_bomb_is_rejected` and `partial_sheet_read_retains_rows_and_pre_damage_layout` continue to cover the production limit and recovery from malformed worksheet XML.

`a_worksheet_inflating_past_the_part_limit_is_too_large` and `a_worksheet_inflating_to_the_part_limit_with_a_bad_checksum_opens_with_a_warning` exercise the exact boundary through workbook open with a 4096-byte test limit: 4097 bytes is fatal despite a smaller directory size; 4096 bad-CRC bytes yield one warning without losing the earlier sheet's cell.

### Acceptance exceptions

- `TRAMP.xls`, `Unknown Data Entry`: X15's whole-column `COUNTIF` still counts trailing blanks for criteria such as `"<> 9999"`, following the Excel 365 probe. The Excel 97 cache matches the integrated parent's used-range result, so these mismatches are expected against that parent. This keeps the X38 decision above; neither the current Excel values for this file nor Excel's compatibility-mode grid extent was measured. Calc regression: `whole_column_criteria_ranges_count_the_blanks_past_the_used_range`.
- Damaged OOXML input `1baf94dcbeeabf28d430fac271eda0490852b42343d9f0b325313c87717d2f20` (`forcepoint-group-range-1.xls`): both parents reject it with a 1 GiB package limit error. The bad-CRC worksheet streams inflate to 323,997 and 632,664 bytes; the second declares 632,636 bytes. The re-sync opens with two worksheet warnings. After conversion, the single root core-properties relationship leads to a part with the same five nonempty namespaced fields and attributes: `created`, `language`, `lastModifiedBy`, `modified`, and `revision`.
- Damaged OOXML input `150097f203a5d18f29c4799a477e403565c95d16a7f03d9503cba73429f4266a` (`clusterfuzz-testcase-minimized-POIXSSFFuzzer-5937385319563264.xlsx`): both parents reject the package with a 1 GiB limit error. The re-sync opens with a bad-CRC warning for `Exp8` (`sheet8.xml`) and a second warning that controls, embedded objects and custom views were dropped. The warnings identify the unreadable sheet but do not name its printer settings. Following the workbook relationship to `Exp8` and inspecting worksheet relationships after `convert` confirms that only its `printerSettings` relationship is absent; the other eleven survive. The audit retains `lost relationship printerSettings in sheet "Exp8"` as an accepted residual of recovering the rest of this workbook. Excel's behavior was not measured.
- `PivotTable-AllSources-input.xlsx` and `PivotTable-AllSources-output.xlsx`: the relationship audit exposed two inherited omissions per file, the Scenario and Consolidate PivotTables, which every build then omitted with a warning. Since X99 both source types are modelled and saved (see "X99 — Scenario and consolidation PivotTable sources"); all seven PivotTable report sheets keep their PivotTables. The two `59932` input and answer workbooks have zero package differences with the repaired external-pivot reader: the `externalLinkPath` losses from preflight are gone.

### Public corpus acceptance

The final release CLI (source checkpoint `bee6d352`, SHA-256 `eb654645f6876af43e78087dffc9a28266b34df788b725c5e094756b7cb2b4b2`, verified against the runner copy) completed 3,707 of 3,707 public workbooks: 3,028 clean, 200 with issues and 479 open errors; no runner failures. Compared with the parity baseline, 31 improved (28 fixed), 3,676 were unchanged, and none worsened. No guard case regressed. Across the 3,225 workbooks that opened in all three builds, no uncapped checked-cell, mismatch or round-trip count was worse than both parents.

`column-style-autofilter.xlsx` is clean (27 checked cells, no mismatches or round-trip differences). Conversion retains all 17 PivotTable reports and all five cache registrations; the external relationship on each cache keeps its `xlPathMissing` type and target. All ten chart annotation cases completed without annotation relationship loss. The only audit keys new to both parents are the two Consolidate PivotTable keys and the Exp8 printer settings key classified above (the Consolidate keys are gone since X99).

The XLSX unit suite passed all 838 tests. The missing-path regression fails with the old `externalLinkPath`-only predicate and passes with the repaired reader; Save As rebasing remains unchanged. In isolation on the final source, `many_listed_controls_read_in_linear_time` passed in 0.56 s against its 3 s limit.

## Formula memory budget

`Formula` is limited to 56 bytes on 64-bit targets by a compile-time assertion (it was 64 bytes at `21d2c18f`; 32-bit targets such as WASM are not checked). Canonical text and shared templates retain their existing inline representation for formulas without imported spelling. A formula that stores a separate formula-bar spelling keeps it alongside the representation in one box, without materializing a shared template. That box is 56 bytes where the old spelling box was 24, so each formula with imported spelling costs 24 bytes more than before and every other formula 8 bytes less; `Formula::owned_text_len`, which undo-memory accounting uses, counts the whole box. JSON fields and XLSX formula-writing behavior are unchanged.

## X71 — Built-in pivot row labels and table borders

Source: [ECMA-376 Part 1, fifth edition (2016)](https://ecma-international.org/wp-content/uploads/ECMA-376-1_5th_edition_december_2016.zip), `OfficeOpenXML-SpreadsheetMLStyles.zip` → `presetTableStyles.xml`, and §18.8.41 (`tableStyleElement`) for element application order. References below are the literal `dxfId` values in the annex XML. `PivotStyleLight16` uses 0–10 for 11 DXFs, consistent with §18.8.41's zero-based definition. `TableStyleMedium2` uses 1–7 for 7 DXFs, and `TableStyleLight9` uses 1–9 for 9 DXFs. In these two annex entries, zero-based indexing would put `wholeTable` past the end of the list, so this audit reads their IDs as one-based. This does not change how workbook DXF IDs are interpreted.

| Preset and element | Spec reference and property checked | Previous behavior | New behavior |
| --- | --- | --- | --- |
| `PivotStyleLight16` `firstColumn` | Element absent; no additional bold for leaf row labels | Mismatch: Show Row Headers added bold to ordinary first-column items | No style-derived bold on leaf labels; explicit cell bold still wins |
| `PivotStyleLight16` `firstRowSubheading`, `secondRowSubheading` | DXFs 3, 2: bold font | Match for bold | Unchanged |
| `PivotStyleLight16` `firstSubtotalRow`, `secondSubtotalRow` | DXFs 5, 4: bold font | Match for bold | Unchanged |
| `PivotStyleLight16` `headerRow`, `totalRow` | DXFs 10, 9: bold font | Match for bold | Unchanged |
| `PivotStyleLight16` `firstHeaderCell` | Element absent; no separate bold override for the first header cell | Match for bold: the first header cell uses the header role | Unchanged |
| `PivotStyleLight16` `lastColumn`, `firstSubtotalColumn`, `thirdRowSubheading`, `thirdSubtotalRow` | `lastColumn` and the third-level elements are absent; `firstSubtotalColumn` (DXF 6) is a fill without bold | Mismatch: grand-total and subtotal column cells, and third-level subheading and subtotal rows, are bold | Unchanged (unmeasured; not changed here) |
| `TableStyleMedium2` `wholeTable` | DXF 7: thin perimeter and inner horizontals, both accent 1 at +40% tint; no inner verticals | Perimeter and absent inner verticals match; missing inner horizontals | Retain the perimeter and add the missing horizontal rules |
| `TableStyleMedium2` `headerRow`, `totalRow` | DXFs 6, 5: header has no border override; totals override the top edge with double, untinted accent 1 | Missing horizontal under the header; totals top matches | Header inherits the horizontal unless it borders the totals row; totals top unchanged |
| `TableStyleLight9` `wholeTable`, `totalRow` | DXFs 9, 7: thin untinted accent-1 perimeter, and a double untinted accent-1 top on totals | Match | Unchanged |
| `TableStyleLight9` `firstRowStripe`, `secondRowStripe`, `firstColumnStripe`, `secondColumnStripe` | DXFs 4, 3: thin untinted accent-1 top; DXFs 2, 1: thin untinted accent-1 left | Mismatch: inner horizontals are drawn whether or not rows are banded; banded columns draw no verticals | Unchanged (not changed here) |
| Shared edge of a header row directly above a totals row | §18.8.41: Total Row applies after Whole Table and Header Row | Where the preset has a header rule, it was drawn on the same edge as the totals' double top | Only the totals row contributes a preset rule on that edge, as between the last data row and the totals row; explicit cell borders are unchanged |

Excel for Mac 16.115.2, object-model measurement: three compact pivot leaf labels had `bold: false`. The absence of a `firstColumn` element applies to the preset, not just compact layout. GridCraft removes that bold override only for the measured `PivotStyleLight16`; other built-in pivot styles still add bold to ordinary first-column labels under Show Row Headers. In the annex only `PivotStyleLight22` and `PivotStyleMedium22`–`28` give `firstColumn` bold. `TableStyleMedium1` and `Medium3`–`Medium7` define the same `wholeTable` horizontal as `Medium2` (with their respective colors) and are not changed here. The table border findings and header/totals rule are spec-only: the Mac object model does not measure style-derived borders. Effective `display` output and rendered cells reflect the corrected presets, including the Medium2 rules in the Format as Table thumbnail. Direct formatting and XLSX preset names are unchanged. This audit checks only the properties described here.

## Display contract: direct borders, notes, gradients, row and column styled positions

Evidence: Excel for Mac 16.115.2, object-model measurement. Every change is to `gridcraft-cli display --json` (v1, additive); see [cli.md](../cli.md#display).

- **`font.color` unchanged:** it stays the colour the text is laid out in, including a number-format section colour (`[Red]`). [inference from the recorded object-model measurements] Range-level display-font reads can omit the section colour; a single-cell read is expected to include it, but that has not been measured directly.
- **`direct_borders`** (new): the cell's own borders, present only where a table style, PivotTable style or conditional format makes the effective `borders` differ. Each side describes that cell alone, not the shared edge with its neighbour.
- **Visible notes** (new drawing kind `note`): Excel lists visible legacy notes in its shape collection. The measured Mac boxes use the VML anchor corners rather than the style's `width`/`height`. The offsets were in points, and when a top offset exceeded the row height the anchor was reported in the next row. GridCraft applies that interpretation with the Mac worksheet geometry profile, to default boxes too, since they are saved with the same anchor numbers [inference for other Mac files and for default boxes]; the workbook's stored VML units and write path are unchanged.
- **Gradient fills:** the model records `<gradientFill>` provenance for a cell's style. Painting and saving still approximate the gradient with the first stop as a solid colour. `display` reports `fill_pattern: "gradient"`. Known gap: conditional-format gradients are read as first-stop solid colours and carry no pattern, preserving the existing rule comparison after saving.
- **Row and column styled positions** (new cells): positions with no stored cell whose style comes from a `customFormat` row or a non-default column are emitted inside the selected stored-cell and spill extent. This bounds even whole-width column styles. The extent is deliberately smaller than Excel's UsedRange when formatted lines extend beyond stored cells.
- **Known storage limitation:** when an explicit blank cell uses the default style but is not stored, it can inherit an intersecting row or column style. Emitting inherited styled positions exposes this existing issue; it does not change how the workbook stores explicit blanks.

## Theme fonts and differential colours

Measured on Excel for Mac 16.115.2 (en_CA), object model: a font with `<scheme val="minor"/>` or `<scheme val="major"/>` shows the theme part's `<a:minorFont>` or `<a:majorFont>` `<a:latin>` typeface, whatever its `<name>` says (`等线`/`宋体` under a Calibri or Cambria theme show Calibri or Cambria; `Calibri` under an Aptos Narrow theme shows Aptos Narrow). A font without `<scheme>` keeps its `<name>`.

- Old rule: a font's face was its `<name>`; only `minor` was modelled. New rule: on read, cell fonts, cell-style fonts and the Normal font (which sets the column geometry) take the theme typeface; `Font::major` models the heading link next to `Font::minor`; the file's `<name>` is kept in `Font::stored_name` and written back while the font still follows the theme, with its `<scheme>`, so an unedited save keeps both. Differential fonts that state a `<name>` with a scheme take the theme typeface the same way and write their stored name back.
- [inference] If the source XLSX has no theme part or no Latin typeface for a slot, the font keeps its stored face and scheme. When GridCraft regenerates the theme, it writes that Latin typeface as empty so reopening does not substitute a different face. Excel's handling of an empty Latin typeface is unmeasured. New workbooks and non-XLSX imports retain their default theme typefaces. Script-specific theme fonts are unmeasured and are not used for scheme resolution. A rich-text run that states a `<scheme>` shows the theme's typeface, as a cell font does (X80).
- BIFF (`.xls`) font records name fixed faces, not theme slots. Import leaves those faces unlinked so conversion to XLSX does not introduce a theme dependency.
- [inference] Changing the theme or pasting between workbooks keeps the face GridCraft shows. A scheme that no longer resolves to that face is omitted on save, and the shown face is written instead of the stored fallback. Naming a font explicitly with `home.fontName` detaches it even when choosing the face already shown; weight and size changes preserve the link.
- A conditional format's font name still doesn't change the face a cell shows. Whether Excel shows a differential font's `<name>` under conditional formatting is unmeasured, so that behaviour is left as it was.

Differential colours, same measurement:

- Old rule: a differential font's `<color theme="1"/>` read as automatic, which a conditional format treats as unset, so a white cell font stayed white. New rule: a differential font keeps a stated Text 1 (`Color::Theme(1, 0)`), which overrides the cell's colour and is written back. Cell fonts still read Text 1 as automatic; an AutoFilter font-colour criterion normalizes it to match those fonts and writes it as explicit Text 1. A differential `auto="1"` is covered under X82 below.
- Old rule: a conditional format's `patternType="solid"` fill without a colour painted nothing. New rule: it paints the window colour, white, on screen, in `display` and in print. [inference] The model does not distinguish absent colour from an unresolved or automatic colour on a differential solid fill. Non-white window colours are unmeasured.

## X69 — Number format alignment and fit

- `_x` reserve. Old rule: `_x` was a literal space everywhere. New rule: grid and `display` text still hold one space for `_x`, and `display` reports it as a space, but the grid lays that space out with the advance of `x` in the cell's font. `TEXT` still returns a plain space, and print (PDF) still measures a plain space, so a print can align `_)` padding differently from the screen.
- Built-ins 37, 38 and 40. Old rule: the ECMA-376 §18.8.30 spellings `#,##0 ;(#,##0)`, `#,##0 ;[Red](#,##0)` and `#,##0.00;[Red](#,##0.00)`. New rule: `#,##0_);(#,##0)`, `#,##0_);[Red](#,##0)` and `#,##0.00_);[Red](#,##0.00)`, as reported by Excel for Mac 16.115.2, object-model measurement. Files keep IDs 37, 38 and 40 on save. Because the writer maps a code equal to a built-in spelling to its ID, a custom code spelled like the new entries is now saved as that built-in, and the old ECMA spellings are saved as custom formats. Built-in 39 keeps its ECMA spelling `#,##0.00;(#,##0.00)`: its Excel `NumberFormat` and `Text` for positive and negative values are unmeasured. [inference] By analogy with 37, 38 and 40, Excel may show it as `#,##0.00_);(#,##0.00)`. The date formats are unchanged and custom codes are not rewritten.
- Explicitly empty ID 0. Old rule: a `<numFmt numFmtId="0" formatCode=""/>` declaration replaced General for every XF with ID 0. New rule: an XF with ID 0 and `applyNumberFormat="0"` reports effective `General`; XFs with ID 0 that don't disable number formatting keep the empty code, as before (unmeasured). Saving writes the empty ID 0 declaration again, with `applyNumberFormat="0"` on every XF written with ID 0. Explicitly empty custom formats still keep their empty sections.
- General fit in grid and `display` cells. Old rule: the candidate used a character budget of `clamp(floor((width - 4) / advance of "0"), 1, 11)` with the sign counted. New rule: the unsigned notation has at most 11 characters, and a candidate fits when its laid-out text, minus sign included once, fits the text room. The renderer can retain more or fewer digits than before, depending on the installed font. Fixed notation for magnitudes at or above the 1E-4 boundary, then scientific, then `#` remain the order of candidates. Print still uses a digit-budget rule, sign included in the 11 characters, and `TEXT` keeps its own rule (sign outside the width), so a sufficiently wide cell containing `-10000000000` prints as `-1E+10` while the screen shows `-10000000000`.
- Rotated numeric overflow. Old rule: `#` overflow used the horizontal span for every rotation. New rule: ±90° rotations use the row height (merged rows included), the room along the writing direction. Every other angle keeps the horizontal span, so the rotation change itself does not introduce `#` for those angles; Excel's behavior at 45° is unmeasured. Stacked text (rotation 255), which the grid lays out horizontally, also keeps the horizontal span.

Compared with Excel for Mac 16.115.2, object-model measurement, the initial General fit matched 4 of 17 measured cells; 11 Calibri and 2 Arial cells still differed. [inference] Glyph metrics are a likely contributor, not a demonstrated explanation for every residual. Excel's object model supplied column widths and displayed text, not glyph advances. For example, the Calibri 12 cell that displayed `10000000000` had a 73 pt column; Supplemental Arial measures those digits at 73.41 pt before padding. Calibri 12 bold cells displayed `1073741824` at 67 pt and `-536870912` at 65 pt; the corresponding Arial Bold strings measure 66.74 pt and 64.06 pt before padding. In the 64 pt Arial 10 case Excel displayed `7096.7742`, whereas GridCraft fit `7096.774194`; those strings measure 47.27 pt and 58.39 pt respectively in system Arial. These font measurements are comparisons, not Excel glyph measurements.

One additional mismatch appeared for a General value in a default-width 54 pt column styled with Liberation Sans 11. Excel and the previous grid display showed `7.691111`; the initial fit change showed `7.6911111`. With Liberation Sans absent and Supplemental Arial as the fallback on macOS, the egui advances are 43.430 pt and 48.727 pt, leaving 6.820 pt and 1.523 pt respectively in the 50.25 pt text room. The corresponding Helvetica Core14 advances are 45.870 pt and 51.986 pt, so the longer candidate would exceed the room by 1.736 pt. [inference] This should clear if the shared table resolves Liberation Sans to Arial-compatible widths. If not, measure which face Excel for Mac uses for Liberation Sans and how many General digits it fits.

General fit now uses the same `gridcraft-fontmetrics` advance table as row AutoFit for covered regular and bold faces. Calibri and Aptos use Carlito, Arial uses Liberation Sans, Times New Roman uses Liberation Serif, and the three source families can use their own entries directly. [inference] These unrounded advances are a proxy for Excel's General fit, not measured Excel advances; the significance and notation rules, text inset, and ±90° extent are unchanged. Italics, other uncovered faces, and candidates with any uncovered glyph keep the existing egui measurement. Row AutoFit retains its own rounding, scale and face coverage. The metrics hypothesis remains open where the table has no coverage and where a difference persists with the table.

## X68 — Mac row AutoFit: wrapped text, merged cells and the floor

Evidence: Excel for Mac 16.115.2, object-model measurement of automatic row heights in public workbooks. All three rules apply to the Mac geometry profile only; Legacy row AutoFit is unchanged.

- **Wrapped text (old rule: average-glyph estimate in pixels against the column width less 6 px).** For Windows-1252 characters, regular and bold advances come from Carlito 1.104 (Calibri), Liberation Sans 2.1.5 (Arial), and Liberation Serif 2.1.5 (Times New Roman). All are OFL-1.1, with original sources pinned in `scripts/fontmetrics/generate.py`. [inference] Each glyph's advance is rounded to a whole point. A line wraps once 1.04 × the sum passes the column width less 3 pt. In the regular Calibri 11 pt calibration, columns of 96 pt and 176 pt bound the fit/wrap threshold; unrounded advances had no feasible scale/inset pair in the sweep. An approximate whole-row sweep minimized mismatches at scales 1.03–1.045. Applying the model to other sizes, weights or families is extrapolation.
- **Fallbacks.** Aptos uses Carlito and italic text uses upright advances [inference]. Other families retain the old estimate. When only a glyph is missing, use its average-glyph em estimate before rounding and scaling.
- **Merged cells (old rule: merged cells never fit their row).** In a one-row merge the anchor and the covered cells count at their font's unwrapped line height, valued or blank (measured: a three-column merge in Arial 14 reads 18 pt; an eight-column merge with a Calibri 16 anchor and Calibri 18 covered blanks reads 24 pt). A merge spanning several rows stays out of the fit: unmeasured.
- **Floor (old rule: the sheet's default height, or the Normal font's line height on custom-height sheets).** When the `<col>` range reaching the last column has a style, the fit starts from that style's font line height instead (measured on default-height sheets: Arial 8 everywhere reads 11 pt, 12 pt with a thick edge, under an Arial 10 Normal font). Custom-height sheets follow the same rule. In one measured row on a sheet with a 12 pt custom default and a Segoe UI 8 column style under a Calibri 11 Normal font, Excel reads 12 pt, not the Normal font's 15 pt. [inference] Because that row saves `ht` below the sheet default, it may simply be left unfitted. Without a column style, custom-height sheets keep the Normal-font floor. Manually sized rows are not fitted.
- **Not changed.** Column AutoFit, column widths, digit widths and PDF export. Accounting-underline height and Franklin Gothic's line height are out of scope.
- **Rich-text residual.** In one measured workbook, a row whose wrapped text has a superscript run reads 18 pt in Excel and 16 pt in GridCraft. This is not a wrap-threshold difference. All of that cell's runs are 11 pt like the rest of the row, so X80's fit to the tallest run doesn't change the row; how much a superscript or subscript run adds to a row's height is unmeasured and not modelled.

## X67 — Sheet defaults from the last column

Excel for Mac 16.115.2, object-model measurement: when a saved `<col>` range reaches XFD, its stored width supplies `StandardWidth`, even if `sheetFormatPr.defaultColWidth` specifies a different width. Previously only `sheetFormatPr` supplied the width. The existing workbook digit width still converts the stored column width; individual columns with a width retain it.

This also qualifies H4: automatic `StandardHeight` follows the font of the XFD column style when present, rather than always using the default cell XF. A valid custom sheet height still wins. The `defaultRowHeight` attribute by itself remains ignored. [inference] Apply these rules to each available field independently, including a singleton XFD range and overlapping ranges (last applied record wins).

A stored column width of 309.410625 characters reads as 1856 pt with a 6 pt digit width. Previously layout capped `<col width>` at 255 characters; it now uses the stored width up to 65,535 characters. [inference] The new bound is for layout safety, not a measured Excel limit: even a full sheet of columns at the bound stays finite at maximum grid zoom. [inference] Apply the same rule to legacy hosts with their existing digit width. `sheetFormatPr` read conversion and the width editor's 0–255 limit are unchanged. As before, a zero or negative width (including `-0`) reads as zero width, and a non-finite spelling such as `INF` or `NaN` is ignored. Unedited widths above the layout bound save with their stored numeric value; noncanonical numeric spellings are normalized on save as before. A regenerated `<col width>` without its own saved value is written up to the read bound on both profiles; previously legacy save capped it at 1790 layout pixels (255 characters). Legacy save keeps its previous encoding through 1790 layout pixels, and Mac save avoids losing a point to rounding for wide columns.

XLSX save keeps an unchanged XFD width and the original `sheetFormatPr` attributes. A distinct explicit XFD width and standard width cannot both survive reopen under this precedence. Previously save wrote XFD's width like any other column's. When they differ, save now omits only XFD's explicit width and its width flags, preserving its style and other column attributes and the widths before XFD; a range ending at XFD is split there. This preserves the standard width, including when the conflicting width came from editing XFD itself: an edited XFD width is therefore not saved, and XFD reopens at the standard width. [inference] Excel's own save behavior for this conflict is unmeasured.

XLSX save converts the column widths and `defaultColWidth` of a sheet opened with the Mac profile using that sheet's digit width. Previously it used the host profile of the workbook's width font, or the current Normal font when the file had no separate width font, which differs only after the Normal font changes in GridCraft. Legacy-profile sheets keep the previous conversion.

The new default height exposed a pre-existing chart annotation bug: fitting rows on open moved the mirrored chart shapes and pictures, so save mistook them for edits and removed their original `chartUserShapes` relationship. Open-time fitting now refreshes fingerprints for previously unmodified annotations after placement. This refreshes the recorded values only: the fingerprints, the record format and the save check are unchanged, and an annotation whose mirrors were already edited before placement is not refreshed. The chart and its annotation parts save intact; later edits still invalidate the original annotations as before.

## Explicit blank cell formatting

Excel for Mac 16.115.2, object-model measurement: a valueless cell with a Normal XF can have no fill or General formatting even when its column has a fill or a text number format. The measurements also include a valueless cell with no `s` attribute overriding inherited formatting; ECMA-376 defaults its XF index to zero.

Previously, GridCraft dropped all valueless Normal records, exposing the row or column format. Now an empty record is redundant only if its interned style equals the style the address would inherit: a custom row format first, then the column format, then Normal. XLSX import and save use that test, so a redundant blank in an opened file is not written back; the address keeps the same effective style. The sparse store moves and restores explicit records without guessing their inherited style. [inference] The same rule applies when the differing explicit XF is not Normal. The source XF index is not preserved when multiple XFs resolve to the same style.

`.xls` import applies the same test to the formatted blanks it receives. The BIFF reader does not report blank cells or rows with plain formatting, so an `.xls` blank with a Normal XF under a formatted column still shows the column format. [inference] Excel shows such a cell as Normal, as it does in XLSX.

An auxiliary value (such as an array cache entry) can cause XLSX save to emit a cell that has no stored record. That emitted cell uses the position's effective style so an omitted `s` cannot unintentionally replace an inherited format with XF zero.

Round-trip number format checks compare the inherited style when a cell record is absent on either side, each side resolved against its own rows and columns. They also compare recorded row and column formats without expanding the grid: a changed line format can affect cells with no record on either side. In particular, an explicit General row format overrides formatted columns; losing that row format can change what absent cells inherit.

Clear Formats, Clear All and Delete keep their previous results. In particular, a cell that Clear Formats or Delete leaves empty with Normal formatting reverts to the line style; undo restores the imported record. [inference] Microsoft's description of Clear Contents as retaining formatting suggests Excel may instead keep explicit Normal in this case; these commands have not been measured on styled lines. An empty record has no contents to clear, so Delete leaves it and its format as they are. Paste Special of values, formulas, or values and number formats and Fill Without Formatting also keep an empty destination record. Sorting rows moves each row's format before its cells, so an empty record keeps overriding the format of the row it travels with.

## X73 — Open warnings name what is dropped

No Excel behaviour is claimed here: these are GridCraft's own warnings. Recovery and saved output are unchanged; only warning text changes.

**A sheet whose XML pass-through can't read.** The old warning always said controls, embedded objects and custom views were dropped. The new warning names sheet-owned relationships that aren't written back, from the same table that decides which relationships depend on sheet XML: controls, embedded objects, pictures, printer settings and custom properties. It excludes control properties read into the model and identifies unmodelled legacy drawing shapes, header/footer pictures and custom sheet views when the recovered worksheet identifies them. Workbook custom views are separate and may still be saved. The `lost relationship printerSettings` audit key is unchanged.

When a control is recovered from its legacy drawing but its original properties part cannot be read, the warning names the properties loss and says that the control was kept.

[inference] When no worksheet metadata can be recovered, or only part of it is (the sheet's stream breaks off, ends with elements still open, or a stray end tag closes the worksheet early so the elements after it are left out), a VML relationship alone does not establish whether the drawing belonged to the sheet, its header/footer or neither. Similarly, workbook custom views do not establish that a specific sheet had a custom view. The warning labels these as possible rather than confirmed losses, in a separate warning: `sheet "Data": shapes of a legacy drawing (buttons, pictures, controls) and custom sheet views may have been dropped`, with "may also" when a confirmed warning precedes it. Recovery and saved output do not change.

**An unreadable slicer part.** The old warning named the missing or unparseable part, and separately named any unmatched frame. If a sheet refers to only one distinct slicer part and has unmatched frames, each frame warns once, naming the slicer and sheet. Without frames each unreadable part warns once and names its target once. [inference] With multiple distinct targets, part and frame counts cannot identify which frames belonged to a broken part. Each unreadable part warns once and the warning lists unmatched frames separately, without assigning them to a part. Multiple relationships to the same part on one sheet count as one target.

**Acceptance.** The public `Exp8` case still reports the bad worksheet checksum, followed by `printer settings could not be read and were dropped`. Corpus comparison: 3,015 files, WORSE 0, BETTER 0, SAME 3,015, GUARD regressions 0. Open warning counts: 1,346 before and 1,346 after; the 15 targeted files account for 43 warnings before and 43 after. Only the wording of the `Exp8` warning changed.

## Round trip: formula spelling

Since the re-sync, the round-trip `formulas` category compares canonical text, so it no longer notices when a save loses the formula-bar spelling a formula was imported with (`A2 * 2`, canonical `A2*2`). That spelling is stored apart from the canonical text (`Formula::display_text`), and the check reads it through that existing accessor; the model is unchanged.

- **New category, not gating.** `formulaSpelling` lists each formula that comes back with the same canonical text but with a different formula-bar spelling: lost, changed, or present only in the saved copy. A canonical difference is still reported under `formulas` and is not counted again here. The category sits in `roundTrip.nonGating`, not in `categories` or `differing`, so it doesn't make a file differ or change the exit code. `totals.nonGatingDiffering` counts the files that have it. Whether it should gate is a lead decision.
- **Cost.** Only a formula that carries a spelling on either side costs anything. For any other formula the check reads two fields, with no parsing, printing or allocation. A formula with a spelling borrows both texts and prints the other side's canonical text only if that side has none. The snapshot already holds each formula's `Arc`, so memory doesn't grow. Example text is built only for the first `--max-report` differences.
- **Writer behavior on this lane's base.** `fmla::to_file` writes canonical text rather than the stored spelling, so `<f>A2 * 2</f>` is saved as `<f>A2*2</f>`. Whether read-back reconstructs the same formula-bar spelling from compatibility tokens for `@` and `#` is untested here.
- **Tests.** The same synthetic package is read back with spaced `<f>` text (no difference) and with canonical `<f>` text (two spellings lost, file still clean). This controls what the read-back sees independently of which spellings the writer preserves. The comparisons also cover a changed or gained spelling, a changed canonical formula (`formulas` only), a shared master whose followers carry no spelling, and a legacy array whose extent changed but whose canonical text did not.
- **Acceptance amendment (lead, 2026-11-29).** The base writer already dropped whitespace, so the original gate used the real save to demonstrate loss and read back the source's own `<f>` for the preserved case. The regression tests now control both read-back packages so they keep testing the check even when the writer starts keeping spelling. The category stays non-gating.

**Corpus.** The selection covers 5,217 public `.xlsx`/`.xlsm`/`.xltx`/`.xltm` files with formulas that opened on base `26c39948`. Each one has at least one `<f>` text containing whitespace or a `SINGLE`, `ANCHORARRAY`, `_xlpm.` or `_xlws.` token, out of 16,434 such files. The selection and the 3,000 guard files overlap, for a total of 7,833 distinct files. Results: WORSE=0, BETTER=0, SAME=7,833, GUARD_REGRESSIONS=0. The existing categories are unchanged.

The grading comparison considers only gating round-trip fields. The `formulaSpelling` counts come from a separate `check --json` pass over the same 5,217 files with the same build. That pass had no errors:

| Source | Selected | Files with `formulaSpelling` | Formulas |
|---|---:|---:|---:|
| calamine | 2 | 0 | 0 |
| closedxml | 17 | 11 | 45 |
| enron | 2,891 | 586 | 136,729 |
| fuse | 1,411 | 666 | 86,778 |
| ironcalc | 114 | 77 | 998 |
| libreoffice | 34 | 10 | 239 |
| poi | 37 | 21 | 280 |
| spreadsheetbench | 709 | 60 | 2,410 |
| vibexcel | 2 | 0 | 0 |
| **Total** | **5,217** | **1,431** | **227,479** |

Most of the losses are whitespace (`G2 + 30` → `G2+30`). The listed examples also show layout that isn't whitespace: number literals (`0.0000000001` → `1E-10`), the quoting of an external sheet reference (`[2]SO2!E86` → `'[2]SO2'!E86`) and a sheet name before `#REF!` (`Conclusion!#REF!` → `#REF!`). Files whose only spelling difference is of those kinds and that have no whitespace in any formula are outside this selection, so the table is a lower bound.

## XLSX save: formula spelling (X77)

Previously the worksheet writer always emitted the canonical file spelling. It now tries the formula's stored presentation text, puts back the same compatibility tokens as the canonical writer, and saves it only when parsing that file spelling yields the model's canonical formula. Token alignment leaves whitespace, number and string literals, and sheet quoting alone. Compatibility prefixes always come from the canonical writer: a presentation that itself mentions one (`_xlpm.foo`, `_xlfn.SUM`) is aligned too, because the reader strips those prefixes and the parse check alone cannot tell `_xlpm.foo` outside a LET from `foo`. The parse check likewise cannot tell `@x`, `x#` or `[@Col]` from their file forms, so only the alignment keeps those out of the file. When the text cannot be aligned or does not parse back to the same formula, the existing canonical export is used. The writer skips this work entirely when no presentation is stored, and still writes text only on the shared master and array anchor. This does not change defined names, rules, validation, or the model.

**Which formulas carry spelling.** XLSX import stores a distinct formula-bar spelling on parsed cells with retained layout or compatibility spellings; a shared formula stores it only on the source master, and an array formula only on its anchor. Formulas already canonical, unparseable formulas, and formulas replaced by import rewrites have no presentation to save. The existing typed edit preserves the presentation only when the re-entered body is exactly the old presentation and resolves to the same canonical formula. A fresh typed formula, different whitespace on re-entry, or a changed formula is stored without presentation. Structural rewrites likewise keep it only when the expression is unchanged. A CLI `FORMULATEXT` probe with a synthetic workbook confirmed imported `A2 * 2` stays spaced after identical re-entry; typing `A2* 2`, changing it to `A2 * 3`, and typing `A2 * 4` into a new cell show `A2*2`, `A2*3`, and `A2*4` respectively.

**Shared output.** Imported shared followers carry no presentation. A separately authored formula saved with its own spelling cannot become a textless follower of a run synthesized at save time; it starts a new run or is written as an individual cell. A cell remains eligible as a follower when it has no presentation or when the writer would save its canonical file text anyway: the presentation equals that text, or the writer rejects it (stale, unparseable, or a legacy export that drops an implicit `@`).

**Tests.** Synthetic workbooks check ordinary whitespace, numeric literal spelling, external-sheet quoting, deleted-sheet `#REF!` spelling, function and parameter prefixes, compatibility wrappers, the `[@Col]` shorthand, shared masters and followers, and array anchors. The edited-formula fixture checks that stale or unparseable presentation falls back to the edited canonical formula, while correct presentation is kept. Two further fixtures check that a presentation's own compatibility prefixes are replaced by the writer's, and that a follower with a rejected or canonical presentation stays in its shared run. The XLSX suite passed 894 tests; the CLI suite passed 172.

**Fail-before.** On the pre-writer-change base, all 11 new regressions and the three updated save assertions fail with the tests alone applied. The stale/unparseable fallback already worked on the base; that regression fails because the valid presentation in the same workbook is also discarded.

The review fixes were checked the same way on the first writer change: the prefix and shared-run fixtures fail there, and the `[@Col]` fixture fails when the alignment step stops rewriting the shorthand (the parse check alone accepts it).

**Corpus gate.** Across 7,833 public workbooks, including 3,000 guard files, every gating result was unchanged: 0 worse, 0 guard regressions, and 0 missing results. The review fixes were rerun on the same selection with the same result (7,833 same), and the `formulaSpelling` counts below did not change.

| Source | Selected | Files before | Formulas before | Files after | Formulas after |
|---|---:|---:|---:|---:|---:|
| calamine | 2 | 0 | 0 | 0 | 0 |
| closedxml | 17 | 11 | 45 | 0 | 0 |
| enron | 2,891 | 586 | 136,729 | 0 | 0 |
| fuse | 1,411 | 666 | 86,778 | 0 | 0 |
| ironcalc | 114 | 77 | 998 | 1 | 1 |
| libreoffice | 34 | 10 | 239 | 2 | 9 |
| poi | 37 | 21 | 280 | 0 | 0 |
| spreadsheetbench | 709 | 60 | 2,410 | 0 | 0 |
| vibexcel | 2 | 0 | 0 | 0 | 0 |
| **Total** | **5,217** | **1,431** | **227,479** | **3** | **10** |

The ten remaining reports have one cause: the reader presents `_xlfn.ANCHORARRAY` as `#` even for operands the parser does not recognize as spill anchors. The parser recognizes a single cell, but not a parenthesized expression, range, union or function result in that position. Those formulas retain a canonical `ANCHORARRAY` call, and their offered `#` spelling cannot be converted by this save rule, so the writer uses the existing canonical file text. That text is the call without its `_xlfn.` prefix (`ANCHORARRAY(F5:F7)`), as the writer produced before this change. The two libreoffice workbooks (`b10c91749557`, `d1fd0530d65d`) have two and seven such cells; the ironcalc workbook (`3ffec91c87e2`) has one (`OFFSET(...)#`). `formulaSpelling` remains non-gating; changing that is a separate decision.

**Saved size.** Across the 5,217 selected workbooks, saving with the matching package extension produced 798,817,307 bytes before and 799,033,173 after (+215,866 bytes, +0.027%); the source files totalled 1,029,518,037 bytes. The five biggest increases as a percentage of source size added 10.5–12.9 percentage points but still saved 27.8–31.3% smaller than source. Six newly exceeded source size, by at most 1.72%. Four of those six grew by 9.30–9.32% of source size versus the previous writer. Larger absolute excesses over source also existed before this change.

The review fixes changed the saved total by −11 bytes against the first writer change, over the 5,216 workbooks that convert directly (the write-reserved workbook was not remeasured). Two measurements of the first writer change with the same build differ by 53 bytes in total, so the change is within run-to-run variation. No workbook newly exceeded its source size.

## XLSX: spill-anchor spelling (X78)

Old rule: the parser accepted postfix `#` only after a single-cell reference, but the reader presented `_xlfn.ANCHORARRAY(x)` as `x#` for any operand, so some formula-bar text did not parse back. New rule: cached `FORMULATEXT` in two public Excel Online workbooks (`b10c91749557`, `d1fd0530d65d`) shows nine non-cell spill spellings: bounded A1 ranges, parenthesized (including nested) cell and range references, parenthesized unions of cells, and `OFFSET` or `INDEX` results (the latter at the end of a range expression). The parser accepts postfix `#` after exactly those operand kinds and parses it to the same canonical `ANCHORARRAY` calls it already reads from XLSX. Combinations the caches don't show, such as a parenthesized `OFFSET` call or doubly parenthesized union, keep the call form. The reader shares the parser's operand predicate, checks that shorthand parses to the same canonical formula in context, and otherwise keeps the call form. Standalone `A1#` remains a spill reference, not a call. A LET or LAMBDA variable named `ANCHORARRAY` doesn't capture the spill operator: `_xlfn.ANCHORARRAY` stays the built-in, as for other newer functions.

Previously the parser discarded whitespace after `#`, so an intersection beginning with a spill reference failed to parse. Now `#` ends the reference and following whitespace can be the intersection operator. In `d1fd0530d65d`, the `FORMULATEXT` cache at `Sheet1!D43` shows `=F31# F31:H32`; accepting it also recovers the cached results at `A44` and `C44`. Whitespace before a binary operator, a closing parenthesis, a comma, or the end of the formula keeps its prior meaning.

Old rule: the canonical writer added `_xlfn.` only to a single-cell anchor and saved other `ANCHORARRAY` calls unprefixed. New rule: it takes `_xlfn.ANCHORARRAY` from the same compatibility catalog as other newer functions. That path covers ordinary cell formulas, shared and array masters, workbook and sheet-scoped defined names, conditional-format rules and thresholds, validation, table calculated-column and totals formulas, and chart formula references. Shared followers continue to have no formula text when saved as a shared run. For cell formulas, the existing spelling preservation rule can put the prefix back onto the retained layout.

Microsoft's [MS-XLSX, Functions](https://learn.microsoft.com/en-us/openspecs/office_standards/ms-xlsx/5d1b6d44-6fc1-4ecd-8fef-0b27406cc2bf) documents the `_xlfn.` convention, but does not enumerate `ANCHORARRAY`; the exact `_xlfn.ANCHORARRAY` spelling is observed in those workbooks' XML. Microsoft's [Spilled range operator](https://support.microsoft.com/en-us/excel/spilled-range-operator) illustrates cell anchors. Excel accepting its displayed non-cell shorthand as typed input or showing it in Excel for Mac is an [inference], not measured. Whether Excel rejects the unprefixed file spelling is also unmeasured.

The regression workbooks are synthetic and created in the tests. They cover the four operand kinds, reparsing the formula-bar text, preserving spaces on save, and prefixing an imported unprefixed cell anchor (which the old writer already handled).

## XLSX: table names and display names

Previously GridCraft read `displayName` (falling back to `name`) and wrote that one spelling into both attributes. Now it also keeps a distinct `name` that is not blank and writes it separately. ECMA-376 Part 1 §18.5.1.2 assigns `displayName` to formula references and the UI and `name` to the object model. Excel for Mac 16.115.2 object-model measurements likewise resolved structured references by display name, not by object-model name. Formula lookup, Name Manager, Table Design collision checks and command lookup remain on `displayName`. A created, renamed or sheet-copied table writes the same spelling into both attributes. An absent, empty or whitespace-only `name` writes the effective display name, as before.

The existing display-name repair still applies. GridCraft keeps a distinct object name through that repair unless it conflicts, ignoring case, with a saved display name, an earlier saved object name, or a workbook- or sheet-scoped defined name that is saved, hidden and built-in (`_xlnm.`) names included. In that case the table writes its repaired display name into both attributes. Excel's file-open repair of split names, including collisions with defined names, is unmeasured; this fallback is an [inference], not an object-model rename implementation. The regression workbooks are synthetic and generated in the tests.

## X82 — Conditional font resets

A differential font can state a part at its default value: `<color auto="1"/>`, `<u val="none"/>`, `<b val="0"/>`, `<i val="0"/>`, `<strike val="0"/>`. In ECMA-376 Part 1, a differential format (`dxf`) applies the properties it states, and these elements state values rather than leave them out.

- Automatic colour. Old rule: a differential `auto="1"` read as no colour stated, so the cell kept its own font colour. New rule: `DxfStated::color` records the stated automatic colour, and a conditional format that applies it paints the automatic (window text) colour over the cell's. This matches Excel for Mac 16.115.2 (object-model measurement), which paints the automatic colour. The window text colour is black; other system colours are unmeasured. Only `auto="1"` counts as a stated automatic colour. `indexed="64"` (system foreground) and colours that don't resolve still read as unset ([inference], unmeasured).
- Underline none. Old rule: the reader already recorded `<u val="none"/>` (`DxfStated::underline`), but the conditional format ignored it, so the cell kept its underline. New rule: a stated `none` clears the cell's underline. This matches the same measurement.
- Bold, italic and strike stated off. Old rule: the conditional format combined these with the cell's font by OR, so `val="0"` could not clear them. New rule: a stated off clears the cell's own value. [inference] Excel's rendering of these three is unmeasured; the rule follows ECMA-376's stated values and the measured colour and underline cases.
- Priority between rules. Old rule: a higher rule that stated a default did not block a lower rule's value for that font part. New rule: the higher-priority stated value wins, including a default; unstated parts can still come from lower matching rules unless `stopIfTrue` stops evaluation. [inference] Excel's precedence for these defaults is unmeasured; the rule follows the precedence for other stated parts.
- Where it applies. The grid, `display --json` and print share `display::conditional_font`. A number-format section colour still wins over stated automatic colour in the grid, `display --json` and print. The grid and `display --json` also give section colours precedence over non-automatic conditional font colours, while print gives those conditional font colours precedence (pre-existing). [inference] Excel's precedence when the two colours disagree is unmeasured.
- Save. Old rule: a stated `auto="1"` dropped out of conditional dxfs and was rewritten as Text 1 in cell fonts and font-colour filter criteria. New rule: it survives in conditional dxfs (including inline `x14:dxf`), cell fonts and filter dxfs; stated `u val="none"` and `val="0"` still survive, and a differential font does not gain an unstated part.
- Out of scope: PivotTable style layers (`pivot::style::merge_dxf`) already honoured stated-off bold, italic, strike and underline, and still treat an automatic colour as unset.
- Custom table styles are not saved (pre-existing), so table-style `auto="1"` does not round-trip.

The regression workbooks are synthetic and created in the tests.

## Upstream sync: GridCraft v0.20.0

`parity/upstream-sync-0.20.0`: upstream release `v0.20.0` (`fc9fd456`) merged into `parity/integration` at `75e2bad3` (Batch 10) by one `--no-ff` merge commit. Merge base `5aa0bd29`; 67 upstream commits, 8 of them release-branch only (version bumps, release merges, nightly signing).

### Conflicts

Twelve files conflicted. Each resolution keeps both sides unless noted under semantic resolutions.

- `Cargo.toml`: takes upstream's `0.20.0`. `Cargo.lock`: the workspace crates move to `0.20.0`, including the fork-only `gridcraft-fontmetrics` (`version.workspace = true`), which is the one lock entry neither parent has. No third-party package version differs from both parents; upstream's `craft-odf`/`craft-ods` entries stay out, as on the fork side.
- `crates/chart/src/render/cartesian.rs`: upstream's style 9 white bar outline and style line widths (`line_style_width`) combined with the fork's per-point bar styles and hairline merging (`BarSink`). `bar_style` takes the style outline as a fallback below the point's and the series' own outline.
- `crates/chart/src/resolve.rs`: upstream's grey palette for explicit styles 1 and 9 (`chart_style_series_color`) beside the fork's chart area fill, area stroke and user shapes in `ChartData`.
- `crates/chart/src/tests.rs`: both test sets; upstream's two `ChartData` literals gain `..ChartData::default()` for the fork's extra fields.
- `crates/xlsx/src/chart.rs`: upstream's `parse_chart_style` (with the `mc:AlternateContent` fallback) beside the fork's number-format helpers.
- `crates/xlsx/src/tests.rs`, `crates/xlsx/src/tests/chart_combo_kinds.rs`, `crates/engine/src/io/tests.rs`: both sides' tests and modules.
- `crates/model/src/lib.rs`: upstream's `ScriptDefault`/`TextDefaults` exported beside the fork's names.
- `crates/engine/src/cmd/data.rs`: the union of both sides' filter exports.
- `crates/engine/src/cmd/data/filter.rs`, `crates/engine/src/cmd/slicer.rs`, `crates/ui-egui/src/grid/menus.rs`: see below.

### Semantic resolutions

- Filters (`crates/engine/src/cmd/data/filter.rs`). Upstream reworked the AutoFilter checklist (#2911, #2912, #2943): `FilterCriterion::Values` gains `identities` (typed checklist identities, saved in an `autoFilter` `extLst`), whitespace-only text joins (Blanks), values match trimmed and Unicode case-folded, and `migrate_loaded_autofilters` rewrites whitespace-only saved values on open. The fork's side had table-owned filters (X50: `FilterOwner`, `filter_values_for`, `data.filterBy` `table`), the formatted display text in choices and colour-filter matching. The merged `filter_by` (line 123) keeps the fork's owner targeting and takes upstream's identities and blanks inference; the choice builders are upstream's, with `filter_choices_for`/`filter_choices_selection_for` (lines 862, 867) added to route them through a `FilterOwner`.
- `visible_formula_text` (`filter.rs:322`) uses the fork's `Formula::text()` (canonical, no `=`) where upstream read the `text` field the fork no longer has. This is upstream's spelling, so `f:` identities in files saved by either build match.
  Checklist identities keep upstream's grammar and use the effective formatted result, including conditional number formats, for the display component. With Show Formulas on, the formula source remains in the `f:` suffix, not the formatted-result component. Known interop limit: when a conditional number format changes the displayed result, upstream v0.20.0 still groups on the base format, while the fork groups on the effective format. Identities saved on those cells are not interchangeable (for example, upstream `d:n:42:42` won't select a `42.00` row in the fork); there is no fallback that would merge the choices again. Excel ignores the GridCraft extension and still reads the ordinary `<filter val>` values.
- Slicers (`crates/engine/src/cmd/slicer.rs`). The fork's ownership and PivotTable selection rules stay. Table tiles group trimmed Unicode case variants and omit (Blanks), like upstream. The tile list and its persisted `s:` identities use the same formatted result, including conditional number formats, even when Show Formulas is on. This keeps distinct tiles such as `42` and `42.00` from filtering in each other's rows.
  The pre-merge fork already let a click on `42` retain a differently formatted `42.00` row, and showed formula text as separate tiles with Show Formulas on. The merge carried both behaviors forward; upstream v0.20.0 instead uses exact tile identities and always uses formatted results. [inference] Excel's grouping in these two cases is unmeasured here; the fix restores upstream GridCraft behavior without changing table ownership or dropping the fork's conditional number formats.
- Filter menu (`crates/ui-egui/src/grid/menus.rs`). The popup checklist (lines 97, 143, 148) uses upstream's `FilterChoice` lists and identity-carrying apply parameters, built for the filter that owns the clicked header (X50). Filter by Selected Cell's Value (line 236) uses upstream's `filter_by_cell_params` and then the fork's owning-table routing.
- Display regions (Batch 11, X79). Built-in dates (`numFmtId` 14 and 22) use the display region on screen. Checklist and table-slicer identities instead use the effective formatted result in en-US, so changing display regions does not change their selection. Checklist labels and their plain `<filter val>` values stay regional; table-slicer labels are regional, but their selection and plain `<filter val>` use the stable tile keys. `slicer.toggle` prefers a stable key to a label, and rejects ambiguous keys or fallback labels.
- Legacy plain values without a checklist or slicer identity use regional display or raw matching if the value matches any row in the criterion's range. Otherwise that value uses the default-region formatted result. If a legacy en-US value also names a different row in the display region, the regional meaning wins. Excel's behavior for plain values across locales is unmeasured.

### Upstream changes that alter parity behaviour

- Charts: an explicit `c:style` of 1 or 9 now gives grey default series colours for 1 to 16 series; style 9 outlines bars in white; styles 1 and 9 widen line series (3 and 5 px). The XLSX reader also takes `c:style` from an `mc:AlternateContent` fallback (8e0d621a, 14bc6757, 9777459e and their follow-ups).
- Filters: a saved `<filter val=" "/>` (whitespace only) becomes (Blanks) plus a `fmtws:` identity on open and can unhide rows it hid before; matching ignores surrounding spaces and folds Unicode case (67bea056, 9187049f, 5f55b755, b1a1eee4, 8cc5022a and follow-ups). The migration runs in the common byte-open path (desktop, CLI and web; XLSX/XLSM and GridCraft JSON can carry such values) and is not an edit: the opened workbook stays clean (`dirty: false`) and has no undo step for the rows it unhides. In the fork a `fmtws:` identity matches the effective formatted result, so a conditional number format that shows whitespace counts, as for `w:` identities. A filter changed in the app saves its identities in an `autoFilter` `extLst` that Excel ignores.
- Workbook text defaults (`Workbook::text_defaults`) are in the model and GridCraft JSON; no file reader fills them yet (989782f1 and follow-ups).
- UI: Enter and Escape no longer dismiss a dialog's error box (#2189).

### Test changes

- `crates/engine/tests/it/filter_whitespace.rs` (upstream): `Table` literals gain the fork's `xlsx_name` and `uid`; slicer tiles are compared by `(label, selected)` from the fork's `SlicerTile`.
- `crates/ui-egui/tests/it/filter_menu_apply.rs` (X50): the context-action tests assert that the table owns the selected cell's identity, as well as the original values, visibility, and undo/redo behavior. Other popup assertions compare criteria without identities where they only test value selection.
- `FilterCriterion::Values` literals in `crates/engine/src/cmd/data/tests.rs` and `crates/xlsx/src/tests/table_slicers.rs` gain `identities: vec![]`.
- `crates/engine/tests/it/cascading_filter_values.rs`: the fork's expectation (slicer criteria outside the worksheet filter's columns leave its choices checked) is kept over upstream's older one; upstream's change that whitespace-only text joins (Blanks) (#2911) merged cleanly into the fork's formatted-value test.

### Public corpus acceptance

Release CLI of this merge against baseline `20261202T104329Z-75e2bad3-intb10`, every public file (40,702; geotab excluded): WORSE 0, BETTER 0, SAME 40,702, FIXED 0, NOT_RUN 0, GUARD_REGRESSIONS 0 (`lanes/upstream-sync-0.20.0/20261202T181233Z/compare.md` in the harness checkout). No public `.xlsx`/`.xlsm` file (33,370 scanned) has an empty or whitespace-only `<filter val>` in a worksheet or table part, so upstream's load-time filter migration has nothing to rewrite in them; other formats were not scanned, and every file grades the same as at baseline.

After the Batch 11 merge (`627a5914`) and the display-region identity fix (`518de368`), the release CLI of `518de368` against baseline `20261202T193124Z-9a099584-intb11`, every public file (40,702; geotab excluded): WORSE 0, BETTER 0, SAME 40,702, FIXED 0, NOT_RUN 0, GUARD_REGRESSIONS 0 (`lanes/upstream-sync-0.20.0/20261202T202650Z/compare.md`). X80 rich-text run survival on the same CLI (6,539 files with runs, `display --json` before and after a `convert` save): 134,902 run cells, 0 lost, 0 changed, 0 gained, 69 files over the 256 MB display cap, identical per file to Batch 11.

## XLSX: regional built-in dates

Old rule: XLSX `numFmtId` 14 and 22 became the fixed codes `m/d/yyyy` and `m/d/yyyy h:mm`,
indistinguishable from explicitly authored codes. New rule: the workbook keeps the built-in
identity, saves the original built-in ID, and resolves the short date or short date + `h:mm`
before layout and overflow. The old spellings remain the `en-US` display and the stable code
reported by `display`'s `number_format` field; width, raw numbers and literal formats are not
rewritten. The distinction follows ECMA-376 Part 1 §18.8.30 and Microsoft's
[built-in number format table](https://learn.microsoft.com/en-us/dotnet/api/documentformat.openxml.spreadsheet.numberingformat).

For a differential format with an inline code, a conflicting code remains literal rather
than being treated as a short date just because a producer supplied ID 14 or 22. When a
differential format is a regional built-in, its required `formatCode` attribute uses the
canonical spelling, not the host's display pattern.

Excel for Mac 16.115.2, object-model measurement: on `en-CA`, IDs 14 and 22 display as
`yyyy-mm-dd` and `yyyy-mm-dd h:mm`, with a 24-hour clock. Canadian English uses Unicode CLDR
48 `cldr-dates-full/main/en-CA/ca-gregorian.json` and `cldr-numbers-full/main/en-CA/numbers.json`.
[Inference] The long date, separate time patterns, date and time separators and ordering, day
periods, month and weekday names, decimal/grouping and currency conventions come from CLDR
rather than an independent Excel measurement. For other regions, the existing regional short
date followed by `h:mm` for ID 22 is an inference, not an Excel measurement. Custom date codes,
IDs 15–21 and the overflow threshold are unchanged.

The native app and browser choose the display region without tying it to the interface
language. On macOS the source is the user's Region setting (`NSLocale.currentLocale`, the
`AppleLocale` preference), and on Windows the user's `Control Panel\International`
`LocaleName`; shell locale variables are not consulted there, so a terminal launch whose shell
exports `LC_TIME=C` or a fixed `LC_ALL` shows dates as a Finder, Dock or Start launch does.
A Region setting that differs from the language's territory is written with the Unicode `rg`
key (`en_US@rg=cazzzz`); the territory of `rg` decides the region. Other Unix systems use
`LC_ALL`, `LC_TIME`, then `LANG`. The browser exposes only its formatting locale
(`Intl.DateTimeFormat().resolvedOptions().locale`), which follows the browser's language
settings rather than the operating system's Region; [inference] a browser set to US English on a
Canadian computer therefore shows `en-US` dates unless the URL sets `?region=`. Print and the
app's worksheet PDF use the display region too. Data export and headless commands default to
`en-US`, not the host; the CLI can request a different explicit region.

Sources that carry a format code but no built-in ID (a date recognised in typed or CSV input,
XLS cell formats as craft-xls flattens them, SYLK formats) read the en-US spellings `m/d/yyyy`
and `m/d/yyyy h:mm` as IDs 14 and 22, so those dates follow the region and still save as IDs
14 and 22, as the XLSX writer saved those spellings before. Any other code from them stays
literal; only XLSX distinguishes a custom `m/d/yyyy` (`numFmtId` 164 and up) from ID 14.

XLS gap: craft-xls `read` exposes each cell format as a flattened string, not its `ifmt`, so a
custom XLS `FORMAT` record spelled exactly `m/d/yyyy` or `m/d/yyyy h:mm` cannot be told from
the corresponding built-in and temporarily opens as ID 14 or 22, matching the previous XLSX
save behavior. Once craft-libs publishes the craft-xls reader that also returns the
number-format IDs (`read_with_number_format_ids`), a separate change moves GridCraft's
craft-xls `rev` and maps formats by ID. The XLSB importer does not read formatting. Neither
format is a save target. The regression workbooks are generated from synthetic worksheet styles
and serials in the tests.

## Rich-text runs (X80)

Behaviour reference: ISO/IEC 29500-1 §18.4.4 `r`, §18.4.7 `rPr` and §18.4.8 `si`; an inline string (`<is>`) holds the same content as a shared string item.

Old rule: XLSX import flattened a shared or inline string with `<r>` runs to its plain text, and save wrote plain strings. New rule: the cell value stays the plain text, and the cell names its runs (text plus the run's `rPr` font) in a workbook table that stores each distinct rich string once. A plain cell pays nothing: the run id fits in the cell's existing padding. Formulas, sort keys, find and CSV see the plain text. Save gives each rich string its own shared-string item with its runs before any phonetic data; inline strings are saved as shared strings, as before. Runs are saved only while they still spell the cell's text, so an edit that replaces the text drops them, including retyping the same text. A formula's cached text result has no runs. A table header cell, saved with its column name, keeps its runs while they spell that name.

Runs travel with the cell through copy and paste (also into another workbook), fill, sort, move, and undo and redo. Paste Values, Paste Formulas, paste-link, a fill that changes the text and Fill Without Formatting drop them. An arithmetic paste drops runs from a new result but keeps the destination's runs when it leaves that destination value alone. [inference] Dropping runs on Paste Formulas and Fill Without Formatting is unmeasured.

Run colours preserve ARGB, theme or indexed source, automatic ink, and tint. Saving indexed runs keeps their workbook palette. [inference] Pasting an indexed run into a workbook where that slot differs preserves the source appearance with explicit RGB; Excel is unmeasured. Cell-level indexed colours already resolve to RGB at import, independently of these run rules. An empty run keeps its properties in the file but has no effect on paint or AutoFit. Malformed font values are normalized by the shared font reader, non-finite sizes are dropped, and font names are capped at 255 characters. XML spelling and child order are not preserved.

The grid paints each run in its own font, size, colour, underline and strikethrough, including rotated text. Row AutoFit fits a row to the tallest nonempty run, by the Mac line height or by size on Legacy sheets; a run without its own font counts at the cell's font. [inference] A cell whose runs are all smaller than its font can fit smaller, subject to the sheet minimum. [inference] Superscript and subscript runs are painted on the baseline and do not independently change row height, as with cell-level vertical alignment today. Excel is unmeasured for these rules. Wrapping for AutoFit uses the tallest run's metrics for the whole cell. The grid uses one underline stroke for all run underline variants, and retains but does not paint outline, shadow, condense and extend. `display --json` adds a `runs` field on cells that have runs (see `docs/cli.md`). The BIFF8 SST reader skips font-run records; XLSB and ODS readers also expose only text to GridCraft, and CSV has no run metadata. Runs in comments, headers and footers and shapes stay plain, and the cell editor can't format part of a cell's text.

Under a conditional format, the grid and `display --json` lay each run over the cell's font after the format, so a run that states no font part shows the format's font, including the stated defaults of the conditional font resets above (an automatic colour, `u val="none"`, bold, italic or strike off). A part a run states itself is kept over the format's. [inference] Excel's precedence between a conditional font and a run's own font is unmeasured. Print and PDF draw a rich cell in its cell font, without its runs.

Typeface discovery includes names stated only by rich runs, so those faces can be bound even when no cell-level style names them. Text escapes decode within each `<t>` before its text is joined with the next run.

**Tests.** Synthetic workbooks cover the shared and inline round trip, runs not saved once they no longer spell the text, a formula result without runs, a table header keeping its runs, formulas seeing plain text, copy, cut, paste into another workbook, undo and redo, sort, fill, a taller run raising AutoFit, and the `display --json` field. The tests use the new rich-text API, so they don't compile on the previous base; that is their fail-before.

**Corpus.** 6,539 of 33,341 public `.xlsx`/`.xlsm` files have `<r>` runs: 137,442 cells name a rich shared string and 85 hold a rich inline string. Over those files plus the 3,000 guard files (9,041 in all), every result was unchanged: WORSE 0, BETTER 0, SAME 9,041, guard regressions 0. On the 6,539 files, 12 differ in a round-trip category before and after (11 `package`, 1 `condFormats`); that check doesn't compare runs. A separate open-save-reopen comparison of each cell's runs covered 215 of the files before the machine's memory limit stopped it: 3,837 cells with runs before and after, none lost, changed or gained. Before the table-header rule, five header cells in one file lost their runs.

**Visual.** On the 120-file visual set, 16 files have runs and 9 were compared; the comparison doesn't read runs, and no row changed against the previous build. Every cell where Excel reports a mixed font has runs that differ in that property: 8 bold or italic, 14 underline, 2 name. Excel also reports strikethrough as unknown on any mixed cell (22 cells). No row in the set has a run taller than its cell's font; the one rich row Excel sizes differently is the superscript case in the X68 notes.

## Date and time function edge cases

- Explicitly omitted required arguments return `#N/A` in the workday and month-offset functions, while a referenced blank remains zero. For example, Excel's cached result in a public test workbook distinguishes `EDATE(,5)` from `EDATE(blank,5)`, and `WORKDAY(date,)` from `WORKDAY(date,blank)`. Using the same rule for an omitted month offset alone is an inference from the required-argument behavior.
- `WORKDAY[.INTL]`, `NETWORKDAYS[.INTL]`, `EDATE`, `EOMONTH`, and `YEARFRAC` reject logical values at the measured numeric positions instead of coercing them to 0 or 1. `WEEKDAY` still accepts logicals; it now propagates a return-type coercion error before rejecting a numeric serial outside its domain (Excel's cached result in a public test workbook: `WEEKDAY(-1,"abc")` gives `#VALUE!`). Only a negative serial was measured; applying the same order to serials past 9999-12-31 is an inference.
- **Empirical:** `WORKDAY[.INTL]` rounds day offsets down. Excel's cached result in a public test workbook has `WORKDAY(45667,−0.9999999)` and `WORKDAY.INTL(45667,−1e−9)` both moving back one working day, while `+1e−9` leaves the start unchanged. Microsoft's [WORKDAY.INTL reference](https://support.microsoft.com/en-us/excel/workday-intl-function) says offsets are truncated; the negative fractional results distinguish rounding down from truncation toward zero.
- **Empirical:** `DAYS360` carries a time rounded to midnight into the following date, instead of always discarding the fraction. Excel's cached result in a public test workbook has `DAYS360(45658,45658.9999999)=1`; at `45658.9999` the date is unchanged. The precise cutoff was not measured; the function reuses the clock functions' existing nearest-second rounding. The carry is specific to `DAYS360`: the same workbooks have `DAYS` and `NETWORKDAYS` dropping the fraction of `46000.999999`. `HOUR`, `MINUTE`, and `SECOND` now reject that carry past the last date, rather than returning midnight. They also take their upper bound from the workbook's date system: in the 1904 system, serial 2957003 is 9999-12-31 and times on that day are valid unless they round to the following midnight. Serials at or above 2957004 give `#NUM!`, as they already do in `YEAR`, `MONTH`, and `DAY`. The 1904 clock bound is an inference, not measured.
- **Empirical:** The [U.S. DAYS360 method](https://support.microsoft.com/en-us/excel/functions/days360-function) normalizes a starting month end to day 30; this includes the fictitious date in the 1900 calendar, as shown by `DAYS360(60,61)=1`. **Inference:** if 1900-02-29 is February's last day, 1900-02-28 (serial 59) is not, so `DAYS360(59,61)` is now 3 rather than 1, and `DAYS360(59,59)` is 0 rather than −2. No cached result covers serial 59. `YEARFRAC` basis 0 still treats 1900-02-28 as February's end; no cached result covers it either.
- **Empirical:** `DATE` caps the positive day argument at the signed 16-bit maximum before calendar overflow, but rejects positive months at or above that bound. Excel's cached result in a public test workbook has `DATE(2025,1,1e15)=DATE(2025,1,32767)` and `DATE(2025,32767,1)=#NUM!`. The [DATE reference](https://support.microsoft.com/en-us/excel/date-function) describes month and day overflow but does not specify these bounds. **Inference:** only the bound itself and 1e15 were measured; a saturating cap is the simplest rule that fits both, so every day above 32767 now counts as 32767. That changes the day-count idiom `DATE(1900,1,45000)` from 45000 to 32767. A scan of literal `DATE(1900,…)`, `DATE(1899,…)`, `DATE(1904,…)` and `DATE(0,…)` formulas in the public `.xlsx`/`.xlsm` corpus found no cached day above 32767 (the largest is `DATE(1900,1,22222)=22222`), and the corpus gate showed no cell that gets worse. Likewise, rejecting the months between 32767 and 1e15 is inferred from the two measured months. The handling of large negative month and day arguments is unchanged.
- These changes don't touch `display` output, so there is no visual gate.

## Financial functions against Excel's cached results (X87)

Behaviour references: [Microsoft's Excel financial function reference](https://support.microsoft.com/en-us/excel/financial-functions-reference) and Excel's cached results in public test workbooks. Rules marked empirical are inferred from those caches, not specified by Microsoft.

- **ACCRINT.** [Microsoft](https://support.microsoft.com/en-us/excel/functions/accrint-function) documents par × rate / frequency × Σ Aᵢ / NLᵢ over the quasi-coupon periods of the odd period. For settlement after first_interest it describes calc_method TRUE as interest from issue and FALSE as interest from first_interest. The empirical rule instead uses q1, the coupon one period before first_interest, and NL1, its normal length. If issue is on or before q1, each whole period from issue to q1 counts 1 and the issue stub counts its days over its own normal length; if issue is after q1 it subtracts days from q1 to issue over NL1. Settlement counts signed days from q1 over NL1. With TRUE and settlement after first_interest, periods ending strictly before settlement count 1 each and the period ending on or after settlement counts its elapsed days over NL1. FALSE omits whole periods on the issue side. The evidence includes both methods, all bases and frequencies, and month-end issue and first-coupon dates, but does not establish the rule for issue on or after first_interest.
- **ODDFPRICE, ODDFYIELD.** Empirical: a whole quasi-coupon period counts 1 toward the odd first coupon, rather than its days over NL. The public evidence isolates the difference under Actual/360 (a 365-day period would count 365/360); fixed denominators under other bases can differ too.
- **ODDLPRICE, ODDLYIELD.** Empirical: under Actual/360 and Actual/365 the quasi-coupon periods are measured in actual days, not COUPDAYS's 360/frequency or 365/frequency.
- **PRICE, YIELD.** For more than one coupon, Microsoft defines DSC as days from settlement to the next coupon; empirically, Excel's cached multi-coupon PRICE and YIELD results instead use E − A under Actual/360 and Actual/365. For a single coupon, the [PRICE equation image](https://support.microsoft.com/en-us/excel/media/o15-xl-price-formula-n-lessorequal-1.png) explicitly defines DSR = E − A. The separate [YIELD documentation](https://support.microsoft.com/en-us/excel/functions/yield-function) defines DSR as days from settlement to redemption. Following these published formulas, single-coupon PRICE and YIELD are not exact inverses under bases 2 and 3 when actual days to redemption differ from E − A. No inspected cache covers that difference. Single-coupon YIELD, DURATION, and MDURATION retain their prior calculations.
- **DURATION, MDURATION.** Empirical: with more than one coupon, the time to the first coupon is (E − A)/E, the same term as multi-coupon PRICE and YIELD, not the days to the next coupon over E. The evidence is one cell: a public Excel 2000 workbook caches 4.94749398222136 for `MDURATION(DATE(1999,1,1),DATE(2007,1,1),0.18,0.09,2,2)`, a 16-coupon bond under Actual/360; E − A gives that value exactly, while the 181 actual days to the next coupon give 4.950152142774259. Excel 2000 is old, and a later Excel could differ; no other cached value supports or contradicts this rule. Basis 3 (Actual/365) has no cell of its own: it takes the same rule by inference, because GridCraft treats both bases through one code path as for PRICE and YIELD. With a single coupon, DURATION and MDURATION are unchanged (days to redemption over E), and no cache covers that case.
- **COUPDAYS.** Empirical: for Actual/actual, GridCraft counts from the previous coupon to that date plus 12/frequency months using DATE arithmetic (no month-end rule; excess days roll into the next month). Counting back from the next coupon using DATE arithmetic fits the inspected caches equally well. PRICE retains the actual coupon period: its cached value needs E = 182 for a bond whose settlement coupon dates are 2023-08-31 and 2024-02-29, while the COUPDAYS model would give 184 for those dates.
- **DISC, PRICEDISC, YIELDDISC, INTRATE, RECEIVED.** These formulas use the same DSM/B or DIM/B term. For Actual/actual, DISC's public caches support using YEARFRAC(settlement, maturity, 1), which averages year lengths over a span longer than a year rather than always using the settlement year's length. The same fraction is used for the other formulas, but the long-span evidence is from DISC.
- **TBILLEQ.** Empirical: a 366-day bill counts as one year (DSM is capped at 365 in the over-half-year formula).
- **CUMIPMT, CUMPRINC.** Empirical: the sum runs over the whole periods inside [start_period, end_period] (start rounds up, end rounds down) and nper keeps its fraction, although Microsoft documents all three as truncated.
- **IPMT, PPMT.** Empirical: per may be fractional up to, not including, nper + 1.
- **FV.** (1 + rate)^nper of Microsoft's formula divides by zero at rate -1 with a negative nper: #DIV/0!.
- **XNPV.** Empirical: Excel's cached results for rates −0.4 and −0.3 are #NUM!, although the formula is defined at both rates. GridCraft rejects negative rates at the worksheet function entry; XIRR retains its own solver for negative rates.
- **Logical arguments.** Public workbook caches show #VALUE! with logical cells in each of CUMIPMT, CUMPRINC, EFFECT, NOMINAL, DOLLARDE, DOLLARFR, TBILLEQ, TBILLPRICE and TBILLYIELD. GridCraft applies that empirical coercion rule across their numeric arguments; the workbooks do not probe every position or distinguish direct literals from reference values. FV retains its observed numeric coercion of a logical payment type; PMT and unrelated core functions were not changed. Numeric text is still a number.

**Residual.** Excel caches 99.56214263670627 for `ODDLPRICE(DATE(2024,3,15),DATE(2024,8,30),DATE(2024,2,29),0.05,0.06,100,2,0)` in a public workbook; GridCraft computes 99.54835766423358. There is not enough evidence to justify changing the US 30/360 February month-end adjustment or quasi-coupon schedule for this case.

**Tests.** All nine lane regression tests fail on the previous base. This lane does not change display output.

## Engineering, math and statistics function results

- Excel's cached results in public test workbooks for `BESSELJ(0,0)`, `BESSELY(1,0)`, `BESSELI(1,0)` and `BESSELK(1,0)` follow low-order approximations, not the previously used higher-precision values. The I/K fits come from Abramowitz & Stegun, [§9.8.1–9.8.8](https://personal.math.ubc.ca/~cbm/aands/page_378.htm); the J/Y fits are Hart's rational and asymptotic approximations as tabulated in Numerical Recipes §6.5. The coefficients are published rather than fitted to workbook cells. Identifying them as Excel's approximations is empirical; the Microsoft function descriptions don't specify the approximation. Higher orders use stable order recurrences.
- The published `J₁` expansion returns about `0.043472746339343` at `x=10`, while Excel's cached `BESSELJ(10,1)` is `0.043472249652254`; the same difference propagates to order 7 and changes sign at `x=-10`. The neighboring `BESSELJ(32,1)` and `BESSELY(10,1)` agree with the published fits within the checking tolerance. Leave those four results unmatched rather than fit a coefficient to `x=10`. Above `x=8` the J caches are not bit-exact with the published fits either (`BESSELJ(10,0)` differs by about 2e-10 relative, inside the checking tolerance), while `BESSELY(10,0)` matches bit for bit with the `-0.934945152e-7` coefficient that Numerical Recipes prints in its Y₀ routine (its J₀ routine prints `-0.934935152e-7`); the shared P₀/Q₀ use the Y₀ value.
- Excel's cached results for `SIN(PI())`, `SIN(2*PI())`, `COS(PI()/2)`, `COS(PI()/2 ± 1e-12)`, `SIN(PI()-1e-12)`, `TAN(PI())`, `TAN(PI()/2 ± 1e-12)`, `SEC(PI()/2 ± 1e-12)`, `CSC(PI()-1e-12)` and `COT(PI()-1e-12)` reveal an empirical range-reduction rule: near a nonzero multiple of π/2, use the low part of π/2 rounded to a 64-bit significand, not the full mathematical low part (`SIN(PI())` caches `1.22514845490862E-16`, not `1.22464679914735E-16`). SIN, COS, TAN, SEC, CSC and COT all apply it. The `1e-7` window is not a measured Excel threshold, and the caches cover only multiples 1, 2 and 4: the low-part term grows with the multiple, so for large arguments the rule's effect, inside and beyond the window, is unmeasured.
- `POWER(-8,1/3)` and `(-8)^(1/3)` share numeric exponentiation. [inference] Recognize a unit fraction only if rounding its reciprocal gives an odd integer and the reciprocal of that integer is exactly the original magnitude in binary64. There is no tolerance around the reconstructed exponent; even denominators and non-unit fractions still fail for negative bases.
- Excel's cached results for `CONVERT(1,"mmHg","Pa")`, `CONVERT(5,"mmHg","Pa")` and `CONVERT(0.05,"MmmHg","Pa")` use the empirical unit ratio 133.322 Pa/mmHg rather than the more precise physical conversion. `Mmph` and `Muk_pt` accept the `M` metric prefix (also see Microsoft's [CONVERT unit and prefix tables](https://support.microsoft.com/en-us/excel/functions/convert-function)).
- Excel's cached results for `T.INV.2T(0.9999999,10)` and `LOGNORM.INV(0.49999999999915673,3.5,10^12)` preserve the small displacement from probability 1/2. For T.INV, T.INV.2T, TINV and CONFIDENCE.T, probabilities within 1/4 of the centre are inverted against the central mass `P(0<T<t) = I_{t²/(v+t²)}(1/2, v/2)/2` and the exact difference `1/2 − q`, rather than against an upper tail whose values near 1/2 are too coarse to place a small `t` (the old bisection gave `T.INV(0.4999999,10^6) = -7.6E-06` instead of `-2.5E-07`). LOGNORM.INV evaluates the first-order inverse-CDF expansion for `|p−1/2| < 1e-9`, a cutoff chosen from its cubic error, not fitted to Excel. `BETA.INV` inverts the complementary beta tail directly above 1/2 instead of solving against a CDF that has rounded near 1.
- `T.INV` at probability 0 gives `#NUM!` for all degrees of freedom, reversing the unsourced 2026-10-31 `#DIV/0!` rule. [Microsoft's T.INV documentation](https://support.microsoft.com/en-us/excel/functions/t-inv-function) specifies `#NUM!` for probability ≤ 0 without a degrees-of-freedom exception. Excel's cached results confirm `T.INV(0,10)`, `T.INV(,10)` and `T.INV(FALSE,10)`; the one-degree result follows the documentation.
- Student-t inverse combines the beta prefactor in logarithms to avoid premature underflow (`T.INV(1E-300,10)` is `-2.56452571894820E+30`). From 1 million degrees on it uses the first four corrections to the normal quantile (Abramowitz & Stegun, Handbook of Mathematical Functions, 26.7.5). Below a one-sided probability of `1E-300` that path inverts a scaled normal tail; below `1E-310` the beta path inverts the log tail. Both derive `ln q` from the supplied probability and tail count so that halving the smallest binary64 probability does not round it to zero. These are numerical switches, not measured Excel thresholds.
- GridCraft's `1E+60` search bound for the Student-t inverse is exceeded at one-sided probabilities below roughly `3.18E-61`, `5E-121`, `1.10E-180`, `3.0E-240` and `9.5E-300` for 1 to 5 degrees, respectively; from 6 degrees on, every positive binary64 probability (even halved for a two-tailed caller) is inside it. Beyond the bound the inverse gives `#NUM!`. It used to return about `1E+60` in magnitude at 3 to 5 degrees: both bracket ends had tiny same-sign residuals, whose product underflowed to zero and passed for a sign change. The shared bisection helper now compares signs. This also rejects out-of-bound `F.INV.RT` roots, such as `F.INV.RT(1E-310,2,10)`; the in-bound `F.INV.RT(1E-290,2,10)` still returns about `5E+58`. [inference] An error is preferable to a clipped quantile; Excel's behavior beyond this bound was not measured.
- Probability endpoints are empirical where the caches and documentation differ: `BETA.INV(1,1,2,0,1)` and `NEGBINOM.DIST(2,10,0,TRUE)` / `NEGBINOM.DIST(2,10,1,TRUE)` all cache `#NUM!`. Negative fractional Poisson counts are rejected before truncation; `POISSON.DIST(-1e-6,5,TRUE)` also caches `#NUM!`.
- Excel's cached results in a public test workbook give `2` for `DECIMAL(" 10",2)` and `DECIMAL("    10",2)`, but `#NUM!` for `DECIMAL(" 10  ",2)`. Skip leading ASCII spaces only. The caches do not separately measure trailing-only spaces or other whitespace, so the parser does not strip them. `BASE(0,2,)` and `BASE(0,2)` both cache `"0"`, while `BASE(0,2,0)` and `BASE(0,2,A1)` with an empty `A1` cache `""`. The omitted token takes the default minimum; a reference to an empty cell supplies numeric zero.
- No visual gate: these are formula-value changes, with no change to display presentation or the `display` interface.

## Text, lookup and reference results (X89)

Behaviour reference: Excel's cached results in public function test workbooks, and Microsoft's function documentation.

- **XLOOKUP / XMATCH.** A blank needle looks for a blank entry, not 0. Microsoft's [XLOOKUP documentation](https://support.microsoft.com/en-us/excel/functions/xlookup-function) documents omitted XLOOKUP needles; extending the cached blank-lookup rules to XMATCH is an [inference]. Linear next smaller / larger compares across types (numbers < text < logicals). In approximate binary modes, an equal key is the first ascending or last descending; without an equal key it returns the next smaller / larger. Exact-only descending ties are unmeasured and retain the first equal key. Wildcard mode with binary search is `#VALUE!`. Microsoft's [regex-mode announcement](https://techcommunity.microsoft.com/blog/microsoft365insiderblog/new-regex-modes-for-xlookup-and-xmatch/4227613) documents mode 3 and substring matching. [inference] Case-sensitive matching (as in REGEXTEST), skipping non-text keys, and `#VALUE!` when paired with binary search are not directly isolated by the cached cells. Mode 3 uses the same regex dialect and limits as GridCraft's REGEXTEST.
- **TEXTBEFORE / TEXTAFTER.** `instance_num` rounds down; an empty delimiter matches at the start (or the end, from the end) for every instance; with `match_end` off, a given instance with every delimiter longer than the text is `#VALUE!`; `match_end` other than 0 or 1 is `#VALUE!`; `if_not_found` from a blank cell gives "". When `match_end` is on, the [documented virtual delimiter](https://support.microsoft.com/en-us/excel/functions/textafter-function) can match even if the literal cannot fit.
- **SEARCH.** A leading `*` matches from the start position; a lone trailing `~` is dropped.
- **NUMBERVALUE.** Tab and line feed are ignored like spaces, a no-break space is not; text of percent signs alone is 0. [inference] Carriage return, vertical tab and form feed are ignored with them (unmeasured).
- **ENCODEURL.** Empirical: the longest result is 32,766 characters; 32,767 out is `#VALUE!`.
- **SMALL / LARGE.** A one-cell reference to a logical or text is no data (`#NUM!`). [inference] LARGE uses the same data coercion as the measured SMALL cases.
- **SUBTOTAL / AGGREGATE 2, 3, 102, 103.** COUNT skips errors and COUNTA counts them (as Microsoft documents for [COUNT](https://support.microsoft.com/en-us/excel/functions/count-function) and [COUNTA](https://support.microsoft.com/en-us/excel/functions/counta-function)); AGGREGATE's error-ignoring options still filter errors before counting. Other codes' error handling is unchanged.
- **MAX / MIN.** An omitted argument counts as 0.
- **SORT.** Errors sort by ERROR.TYPE number, reversed when descending (measured for `#DIV/0!`, `#NAME?` and `#N/A`; other error types are an [inference]). SORTBY was not measured with errors in its keys and retains its previous ordering.
- **SHEET.** An error argument is returned as is; SHEETS is unchanged.
- **ROW / COLUMN.** `COLUMN` of one whole row runs to column 16,384; value reads of a single row already kept their full width. Whole columns and multi-row whole-line blocks still trim to the used range. Unmatched: `Ranges!A18 =MAX(ROW(Sheet2!B:B))` is 1,048,576 in Excel and 7 in GridCraft. Supporting a full column's logical array shape without forcing full-height materialization, and keeping that shape consistent with value reads, needs an evaluator design decision.
- **LAMBDA.** Trailing optional parameters may be omitted; XLSX saves the declaration as `_xlop.b` and uses as `_xlpm.b`. An omitted parameter still occupies a position before a required one ([inference] retained positional arity). See the [MS-XLSX lambda-parameter grammar](https://learn.microsoft.com/en-us/openspecs/office_standards/ms-xlsx/3d025add-118d-4413-9856-ab65712ec1b0).
- **ANCHORARRAY.** `_xlfn.ANCHORARRAY(<expression>)` is the spill of the one cell the expression refers to. Postfix `#` and a qualified call select that operation even under a same-named LAMBDA; an unqualified lexical call still selects the LAMBDA (X42/X78). The canonical unqualified model name still selects the operation outside that scope; Excel's handling of the unprefixed file spelling is unmeasured.
- **TEXT.** When rounding `h:mm:ss` at the end of December 31, 9999 carries into year 10000, `TEXT` returns `#VALUE!`, as for `yyyy-mm-dd hh:mm:ss`. [inference] The shared clock formatter applies the same limit to other clock tokens, to cell display (`########`), and under the 1904 system. Elapsed sections without a calendar part retain their previous duration handling; their upper rounding boundary is unmeasured.

**Visual.** No visual corpus gate for this calc lane. The shared clock formatter can change the displayed text at the date limit; numfmt's golden vectors cover the boundary.

## Matrix and least-squares results (X92)

Behaviour reference: Excel's cached results in public test workbooks, Microsoft's [MINVERSE documentation](https://support.microsoft.com/en-us/office/minverse-function-11f55086-adde-4c9f-8eb9-59da2d72efc6), [LINEST documentation](https://support.microsoft.com/en-us/excel/functions/linest-function), [MS-OI29500 §18.17.7.195](https://learn.microsoft.com/en-us/openspecs/office_standards/ms-oi29500/85a7e2ec-1961-40b4-ad59-6f91de000cf7) and the [GROWTH article](https://learn.microsoft.com/en-us/troubleshoot/microsoft-365-apps/excel/statistical-functions-growth) (LINEST uses QR decomposition from Excel 2003, KB 828533).

- **Legacy range endpoint (residual).** An array-entered `TRANSPOSE(LINEST(OFFSET($T$5,$S$2-ROW($T$5),0,1,1):$T$370,OFFSET($U$5,…):$U$370,1,0))` over numeric cells caches `#VALUE!`; GridCraft returns coefficients. [Microsoft's array-of-ranges example](https://support.microsoft.com/en-us/excel/how-to-correct-a-calc-error) establishes that an OFFSET can be lifted over a height array, but not which single-element arguments and reference consumers lift in an Excel legacy formula. A formula spelling check is not equivalent to checking the evaluated argument shape (for example, an explicit `@ROW(...)` is scalar). The range operator is unchanged pending measurements; the originating cell and its dependants remain residuals.
- **MINVERSE.** LU decomposition with partial pivoting (first row with the largest magnitude), then forward and back substitution per identity column. Microsoft documents `#NUM!` for matrices that cannot be inverted and an accuracy of about 16 digits, not a cut-off. **Empirical:** a finite nonzero pivot counts even if very small. This elimination order reproduces an Excel 97 cache of a 6×6 matrix with an ill-conditioned 3×3 cross-product block (years near 1983 and their squares), and an Excel 2002 cache of the exactly singular `{1,1,3;2,3,-1;5,7,1}`. Exactly zero or nonfinite pivots still return `#NUM!`. [inference] An overflowing inverse entry and any entries made nonfinite by its propagation are `#NUM!`. Structural zeros don't carry overflow to independent entries (0 · ∞ would be NaN). Excel's result for an overflowing inverse is unmeasured. The old near-zero clean-up of the result is gone. Residual: the singular `{1,-2,4;2,-3,5;3,-4,6}` caches 2251799813685246.2 where this elimination gives 4503599627370493.5, and the difference propagates through MMULT. Nothing is fitted to that rounding discrepancy.
- **LINEST, LOGEST, TREND, GROWTH: collinear columns.** GridCraft retains its established left-to-right predictor order. Microsoft specifies the dropped-column statistics but not which redundant predictor Excel retains. One public TREND workbook with a single known y and no intercept distinguishes the choices: `TREND(F2,G2:G10,H2:H10,FALSE)` caches 12/654, consistent with keeping predictor 3 (the largest); GridCraft keeps predictor 1 and gives 2.5. This choice remains a residual pending independent evidence; predictions at the known x's do not distinguish the choices.
- **One known y.** A single known y is a row as well as a column. When known_x's rows don't match it but its columns do (one column), each row of known_x's is a variable observed once (`TREND(F2,G2:G10)` and `TREND(F2,G2:G10,,FALSE)` cache 12; `TREND(F2,G2:H10)` and `TREND(F2,G2:G10,0,FALSE)` stay `#REF!`).
- **Pre-2003 LINEST caches (residual, not fitted).** A workbook in manual mode with `calcId` 0, later saved by Excel 2013, caches a degree-5 polynomial `LINEST(AA733:AA1098,AP733:BC1098,TRUE,TRUE)` whose coefficients differ from the exact least-squares solution by up to 1.5e-8 relative. GridCraft's QR agrees with a 60-digit solution to about 2e-12. Normal equations with the constant column first, solved by Gaussian elimination with partial pivoting, reproduce the cache to 4.5e-14, consistent with the pre-2003 algorithm described in KB 828888. Thirty dependant cells remain as residuals; no checker change.
- **MMULT (unchanged; residual upstream of it).** A legacy `{=MMULT($B$3:$D$5,AV60:AV62)}` over a 3×3 colour matrix differs from its cache in the last bit. MMULT over the *cached* inputs gives the cache exactly, so the cache says nothing about MMULT. The inputs differ instead: `AV60 = Y60^INDEX(…)` = `0.6210045662100456^2.2909036818053137` is cached as 0.33573769210092241, while the correctly rounded value is 0.33573769210092247, one binary64 step away. Colour-space cancellation and trigonometry downstream amplify the difference into four gating cells (`O215`, `P215`, `W215`, `W218`).
- No visual gate: these are formula-value changes; `display` presentation is unchanged.

## Reference and array evaluation (X93)

- **Whole-line extent.** ROW and COLUMN keep the explicitly bounded coordinate axis of a whole-line reference (for example, `ROW(1:175)` is 175 coordinates). Dense value reads keep their original trimming policy: basing the perpendicular width on whether a live spill crosses the materialization cap made it order-dependent. Whole-column results are still sized to the materialized used range rather than the grid; [inference] unrelated cells or spills that extend the sheet can change that shape. Exact logical extent, including `MAX(ROW(Other!B:B))`, needs a separate evaluator design.
- **Value-array residuals.** `COLUMNS(D:IZ+0)` can report only the used-width portion rather than the 257 logically addressed columns. The dual case, `ROWS(200:374+0)`, can report fewer than 175 rows. Restoring exact dense value-array shapes without adding calc-order-dependent results belongs in the logical-extent lane.
- **Defined names.** [MS-XLSX formula syntax](https://learn.microsoft.com/en-us/openspecs/office_standards/ms-xlsx/3d025add-118d-4413-9856-ab65712ec1b0) defines the unqualified bang reference. In a defined name GridCraft resolves it on the formula's sheet, including from a different scope, and retains the leading `!` on save.
- **Array results.** IFERROR/IFNA replace corresponding errors with corresponding alternate values. `N` accepts a range under the documented [Office array and normal formula rules](https://learn.microsoft.com/en-us/openspecs/office_standards/ms-oi29500/c45b0396-bc38-4fd6-abf7-9782b7d6f926). Linked array member caches are retained for recalculation fallback and reseeding an XLSX export.
- **IFERROR broadcast residuals.** Excel for Mac 16.115.3, using the object model with synthetic constant arrays, returned 40 for `INDEX(IFERROR({#N/A;#DIV/0!},{30,40}),2,2)` and 2 for `INDEX(IFERROR({1;2},{30,40}),2,2)`. GridCraft currently returns `#REF!` for both: the first array controls the result shape and an unused alternate is not evaluated. Extending the shape and deciding when to evaluate the alternate belong in a separate broadcast/laziness lane.
- **Measured scalar and coordinate cases.** Excel for Mac 16.115.3, object model, new unsaved workbook, 2026-12-04: `AVERAGE(4,2,)` → 2; `IFERROR(ERROR.TYPE(HYPERLINK(NA(),"Click")),0)` → 7 (`#N/A`); `IFERROR(ERROR.TYPE(IRR({-1,#REF!,2})),0)` → 3 (`#VALUE!`); `IFERROR(ERROR.TYPE(COLUMN(IF({TRUE,TRUE},{#N/A,2}))),0)` → 7 in its first position (`#N/A`). Each has corroboration in one public workbook. [inference] AVERAGE treats interior omissions and omitted arguments on either dispatch path the same; HYPERLINK propagates other link-location errors unchanged; IRR applies the same array-member rule to all error types, without changing scalar error propagation; ROW and COLUMN preserve errors and array shape for other mixed arrays. MAX/MIN's omission behavior predates X93.
- **Residuals.** One public workbook each is insufficient to change default database criteria handling for text logicals and `~~`, scalar FREQUENCY handling of a logical, or legacy implicit intersection inside another scalar expression's IF, IFERROR, or IFNA. These retain base behavior. The blank-bin FREQUENCY rule is separately supported by cached results in two public workbooks.
- **Formula text residual.** The exact `@` spelling of `(A1, A1+A2)` as reported by FORMULATEXT has only one public workbook as evidence, so the reader keeps its previous treatment pending an Excel probe.

## Cancellation and function results at numeric boundaries (X94)

- [Microsoft's floating-point arithmetic note](https://learn.microsoft.com/en-us/troubleshoot/microsoft-365-apps/excel/floating-point-arithmetic-inaccurate-result) describes compensation when addition or subtraction produces a result at or very close to zero (its `=1.333+1.225-1.333-1.225` example shows 0). It gives neither a numerical threshold nor a rule about where in a formula compensation applies. GridCraft applies an empirical bound of `2 * f64::EPSILON * max(abs(lhs), abs(rhs))` to opposite-signed terms when the `+` or `-` is the root of the cell's formula (element by element for an array result). The operator rule does not apply inside parentheses, function arguments (`SUM(A1-B1)`), `IF` branches or comparisons, nor to intermediate steps of a chain. Excel's cached result in a public test workbook for subtraction of `6425091.5382533884 − 6425091.5382533865` is zero; the stored operands are two representable binary64 steps apart. In a scan of public formulas that are chains of cell references joined by `+`/`-`, all 963 nonzero final steps within this bound cached zero (239 files). The scanned caches also show compensation beyond this bound, so it is conservative rather than Excel's exact rule.
- **SUM and SUBTOTAL (X103).** The same bound now applies once, to the last numeric addition of `SUM` and [SUBTOTAL](https://support.microsoft.com/en-us/excel/functions/subtotal-function) 9/109, not to intermediate steps. Arguments and reference areas are read in order, each range or array row-major, into one running sum (an array argument is no longer summed on its own and then added). Text, blanks and logical values in ranges or arrays do not advance the sum; direct `SUM` scalar coercion is unchanged, so a direct `FALSE` adds a numeric zero. Numeric zero is an operand, not a blank. [inference] An omitted `SUM` argument (`SUM(a,b,)`) is skipped like a blank in a range. No cache distinguishes it from a numeric zero; the scalar regression test pins the inference until an Excel measurement. `SUBTOTAL` applies its existing row and nested-total filters before adding. There is no compensated running sum: for example, Excel's cached `SUBTOTAL(9,…)` over 1824.48, 6081.59 and 1520.4 is 9426.47, matching ordinary left-to-right summation rather than compensated summation.
- **Cache evidence and limits.** Replaying cached inputs in public XLSX/XLSM workbooks gives 107 additional exact matches for `SUM` (40 workbooks) and one for `SUBTOTAL(9,…)` over −4261663.0675, −606136.6784, −606136.6784 and 5473936.4243. GridCraft itself changes 106 of those `SUM` cells and the `SUBTOTAL` cell, all to their exact caches; the 107th `SUM` already evaluates to zero because its precedents recalculate to exactly opposite values. None of the 115 raw zero-cache candidates moves away. A separate tolerance-zero check of 646 public workbooks reports 167 new mismatches, 268 cleared and 532 already-mismatching numeric results farther from their caches. The new mismatches and moves farther are all in two stale-cache workbooks and do not gate. The discriminating `SUM` cases are reference inputs; the same function uses the same addition for arrays and scalars. `SUBTOTAL(109,…)` uses the same sum as 9 after its different row filtering, not on the strength of a separate discriminating cache. `AGGREGATE(9,…)`, `SUMIF` and `SUMIFS` had no positive cases in the replay and are unchanged. The `SUM` aggregation of `GROUPBY`/`PIVOTBY` remains unchanged and untested for this rule; `SUMPRODUCT` was not replayed and is unchanged.
- **Residuals.** Five `SUM` caches are zero with last additions outside the bound (last step relative to the larger operand): `SUM(Y74:Y76)` about 2.24ε, `SUM(N9:N20)` 3.12ε, `SUM(AE32:AE40)` 3.51ε, `SUM(J98:J103)` 5.58ε, each a single-column block, and the single-row cross-sheet `SUM(YTD!B24:M24)` 6.41ε. An additional `SUM(D86:AL86)` caches zero even though its last cached numeric inputs are zeros from formulas: any cancellation precedes those additions, and skipping numeric zero to fit this case would be a different rule. A separate cached `SUBTOTAL(9,…)` of eight exactly opposite pairs is zero where the left-to-right sum leaves `2.7939677238464355e-9`; its final step is about `2.47 * f64::EPSILON` relative to the operands and stays outside the bound.
- **NORMDIST residual.** [Microsoft](https://support.microsoft.com/en-us/office/normdist-function-126db625-c53e-4591-9a22-c9ff422d6d58) publishes the normal density formula. Six cached densities in a public test workbook are `#NUM!` where the formula gives a positive subnormal (for example `NORMDIST(220,106.77495671865321,3.0108603179153022,FALSE)`). Every corresponding row also caches a finite `SUM` over the same error cell. Returning `#NUM!` merely moves six mismatches from densities to sums, so leave both functions unchanged.
- [COUPDAYBS](https://support.microsoft.com/en-us/excel/functions/coupdaybs-function), [COUPDAYS](https://support.microsoft.com/en-us/excel/functions/coupdays-function), and [COUPDAYSNC](https://support.microsoft.com/en-us/excel/functions/coupdaysnc-function) describe day counts relative to the coupon schedule. Empirically, with a blank settlement (serial zero) in the 1900 system, `COUPDAYBS(blank,40782,2,0)` is zero, `COUPDAYS(blank,40782,2,0)` is 180, and `COUPDAYSNC(blank,40782,2,0)` is 57. There is no before-epoch coupon to represent: count to the first on-calendar scheduled coupon from January day zero. The cached evidence (three public test workbooks) is all basis 0; bases 1–4 follow the same coupon dates without their own evidence, and the 1904 system, where serial zero is a real date, keeps its earlier behaviour.
- [PRICEMAT](https://support.microsoft.com/en-us/excel/functions/pricemat-function) uses days from issue to maturity and from issue to settlement. Excel's cached `PRICEMAT(39500,39551,blank,0.13,0.22,0)` in a public test workbook counts its blank issue date as January day zero, not January 1, under 30/360.
- [AMORDEGRC](https://support.microsoft.com/en-us/excel/functions/amordegrc-function) documents the depreciation coefficients and the final two years' rates, but not when intermediate rounding happens. Excel's cached `AMORDEGRC(12064,39573,39782,285,5,0.14,4)` in a public test workbook is 604 rather than 603; carrying full-year depreciation unrounded and rounding only the returned amount agrees with that cache. It is the only public cache that tells the two rounding orders apart: the other public AMORDEGRC caches (two workbooks) agree with both, except the terminal-period `AMORDEGRC(12420,39508,39608,356,5,0.19,3)` = 1326, which neither gives (625) and which stays a residual.

No visual gate: the changes affect calculation, not display formatting or the display schema.

## X95 — Save-and-reopen residuals

- **Drawing attachments.** Preserve a chart frame's click and hover hyperlinks on its `cNvPr`, just as for a picture or shape (ECMA-376 Part 1 §21.1.2.3.5). For an embedded picture with an `a14:imgProps` editing layer, keep its effects and the internal HD Photo part together and write them into the regenerated blip's extension list. The displayed raster and optional SVG fallback are unchanged. The layer is emitted only while its picture is written; it is not decoded for display.
- **XML escaping.** Workbook defined-name `name` and SpreadsheetML number-format `formatCode` are `ST_Xstring` (ECMA-376 Part 1 §§18.2.5, 18.8.30, 22.9.2.19). They now encode/decode escapes instead of stripping XML-forbidden characters. This retains legacy spellings and format code bytes, not a claim that Excel permits such a spelling in its name editor or applies a particular interpretation to an escaped NUL in a format. Differential fonts also retain the charset and any family they state, family 2 included (cell fonts leave 2 implicit; a differential font writes only what it states).
  - **Known gap (pending Excel measurement):** cell and defined-name formula text (`ST_Formula`, derived from `ST_Xstring`) still does not handle `_xHHHH_`. A reference using an escaped spelling (such as `Foo_x0041_`) no longer matches the decoded defined name and evaluates to `#NAME?`; before X95 both spellings were kept undecoded and matched. The XLSX writer still strips XML-forbidden characters from formula text. For imported XLS and XLSB cell formulas referencing a name with such a character, keep the saved value and warn instead of writing a broken reference. XLSB checks rendered formula tokens because the pinned decoder does not expose `PtgName` identity; quoted text and qualifiers are not name tokens. Both binary readers retain defined-name formula text as imported (a definition has no saved value to fall back to). The Excel measurement may allow formula escaping to replace this fallback.
- **Shared strings and metadata.** The SST reader accepts `sstItem` from the early SpreadsheetML vocabulary as well as modern `si`; the early item spelling is illustrated in Part 1 §12.3.15. The relationship audit treats the tables as unused only after reading a complete, unambiguous workbook sheet list and finding no indexes on any listed sheet (Part 1 §§12.3.10, 12.3.15 and 18.3.1.4). Empty or unreadable sheet parts, missing bindings, and incomplete scans do not establish non-use.
- **Defined-name audit.** Part 1 §18.17.2.5 specifies that names are not case-sensitive. Compare case-insensitive spelling, scope and formula together. Like name lookup and save-time deduplication, the fold is ASCII-only, so a non-ASCII case pair may still be reported. The writer continues to retain the first entry and warn for later duplicates in the same scope, even when their formulas differ; the audit still reports a lost conflicting formula.
- **Residuals.** Scenario/Consolidation PivotTables were warned omissions here; X99 models them. CUBE value metadata is retained for unchanged values but not when recalculation replaces unsupported CUBE results with `#N/A`. Shape and WordArt picture fills are not modelled. The picture missing its required `blipFill` (Part 1 §20.5.2.25 and Annex A.4.5, `CT_Picture`) has no valid image reference. The worksheet with a bad checksum still cannot supply the original printer attachment. SmartArt and external-only linked pictures are handled separately.

No visual gate: these changes do not add drawing rendering or change the display schema.

## Open refusals: stored sheet names and default-password encryption (X96)

Behaviour reference: [MS-XLS] 2.4.28 BoundSheet8, [MS-XLSB] 2.4.316 BrtBundleSh, [MS-OI29500] [§18.2.19](https://learn.microsoft.com/en-us/openspecs/office_standards/ms-oi29500/ebf12ea5-2bb4-4af5-ab26-563f22d3f895), [MS-OE376] [Part 4 §3.17.2.3](https://learn.microsoft.com/en-us/openspecs/office_standards/ms-oe376/e531ebe0-a152-4978-a876-28e2a68f746e), the product behavior notes of [MS-XLSB] 2.4.311 and 2.4.312, [MS-OFFCRYPTO] 2.4.1 and [MS-XLS] 2.4.191 and 2.4.206. No Excel measurement.

- **A sheet stored as `History` (changed).** The `.xls` and `.xlsb` imports checked each stored sheet name with `Workbook::check_sheet_name`, the rule for naming a sheet in GridCraft, which also refuses `History` because Excel reserves it when a person names a sheet. Neither BoundSheet8, BrtBundleSh nor [MS-OI29500] §18.2.19 reserves it, and a public `.xls` test workbook stores a sheet under it. Old rule: the import failed with `"History" is a reserved name`. New rule: the imports use `Workbook::check_read_sheet_name`, the same rules without the reservation; the sheet opens and saves as `History`. Creating or renaming a sheet still refuses the name. The XLSX reader already kept it; the ODS reader still renames it to `History (2)` with its warning (unchanged, no evidence in this lane).
- **Names the binary formats forbid (changed, lead ruling).** The `.xls`/`.xlsb` adapters repair blank or overlong names, names containing `: \ / ? * [ ]`, U+0000 or U+0003, and names beginning or ending with an apostrophe. The adapters strip the two controls before calling the unchanged XLSX/ODS repair rule: drop forbidden punctuation and end apostrophes, cut to 31 characters, use `Sheet<n>` for an empty result, and add ` (2)`… to avoid a collision. The repair warns once (`RENAMED`). The first repaired sheet reserves `History` only when it occupies the first file sheet position. Duplicate stored worksheet names are refused, including invalid names. Duplicate checks, repair and reference matching follow GridCraft's existing ASCII-only case folding; non-ASCII case folding needs a coordinated model, parser and writer policy. Unambiguous cell formulas, defined names and imported data-validation formulas follow the new name; BIFF print areas and titles are local coordinates by the time they enter the model. Conditional formats, hyperlink locations, chart series and pivot sources are not imported from either binary format by these adapters. BIFF's decoded AutoFilter range is not imported; XLSB skips the filter and print built-in defined names.
- **Ambiguous binary references (lead ruling).** If a formula qualifier matches a forbidden stored worksheet name that can also read as a 3-D span or external reference (for example `a:b` or `[1]Data`), the adapter refuses the workbook with an explicit message instead of changing what the reference points to. Without a matching qualifier, the repair proceeds. The guard checks source formula text exposed by the pinned readers, including decoded BIFF conditional formats, validations and print definitions, before any model parse or normalization. The pin does not expose genuine BIFF external `PtgRef3d` references as text: those formulas continue to keep their cached values, and an unrelated unsupported link is not itself a reason to refuse the workbook. Revisit this guard on a craft-xls pin bump. Lossless repair of ambiguous references needs a reader API that accepts the name map before rendering or returns typed sheet and workbook identity. Excel's behavior with the malformed names is unmeasured.
- **Guard precision.** Only a qualifier the formula grammar can read as a span (`:`) or a workbook-qualified reference (leading `[digits]`), or a quoted empty sheet name, can trigger the guard. Trailing brackets do not make a local qualifier external. Built-in BIFF `Print_Area` and `Print_Titles` definitions are exempt only when they are direct references (or unions of references) to the Lbl's owner; the adapter stores their coordinates on that owner. It checks each qualifier against the owner's exact spelling and quoting from craft-xls. If a span could render identically, including when a skipped sheet could supply an endpoint, or the print definition otherwise does not prove an owner-local target, matching ambiguous qualifiers still trigger refusal. A public `.xls` test workbook has two owner-local print built-ins with a local-only bracket qualifier, and no external SupBook; its two formula cells are unqualified local sums.
- **Validation scope (aligned by X100).** At X96, interactive create/rename did not check U+0000 or U+0003, the XLSX writer did not refuse end apostrophes or the two controls, and XLSX, ODS and JSON imports could present such names to the writer. X100 (below) puts one rule in the model and uses it on every path; it also supersedes this section's `History` notes for ODS and for the first repaired sheet.
- **Default-password encryption (changed).** Excel encrypts some protected workbooks with no password to open using the default `VelvetSweatshop` ([MS-XLSB] notes on 2.4.311 and 2.4.312; [MS-OFFCRYPTO] note on 2.4.1 for ECMA-376 documents). GridCraft tries that password once for Agile or Standard encryption only when none was supplied, and asks for a password if the verifier does not match. A successful open has no inherited save target, so ordinary Save asks for a destination; the saved copy is not encrypted. The info bar states that explicitly, alongside the VBA warning when present. A public `.xlsx` test workbook with `workbookProtection lockStructure` opens this way.
- **Password notice with VBA (changed).** A successful open with a user-supplied password also keeps the unencrypted-save notice alongside the VBA warning. Previously the VBA warning replaced it.
- **`.xls` encryption.** craft-xls already decrypts RC4 and RC4 CryptoAPI `.xls` workbooks with the default password ([MS-XLS] notes on 2.4.191 Password and 2.4.206 Prot4RevPass); an `.xls` with any other password, or XOR obfuscation, is refused as before. GridCraft has no `.xls` password prompt.
- **Explained, unchanged.** Ten chart-only `.xls` files have only `BoundSheet8.dt = 2` and their sheet BOFs have `dt = 0x0020`. craft-xls skips chart sheets and refuses the resulting workbook without worksheets. In a public `.xlsb` test workbook, the shared-string record at stream offset 38 declares two PhRuns with 16 bytes left, not the 20 bytes [MS-XLSB] 2.5.103 requires. The sample's layout is consistent with two 6-byte runs and a 4-byte trailer, but is nonconforming as documented; whether a compatibility interpretation is warranted is an upstream reader question, not evidence the pinned size check is wrong. A package using OpenOffice.org 1.x's `application/vnd.sun.xml.calc` mimetype is not an ODF spreadsheet. A damaged XLSX package whose optional parts fail their checksums is charged the full part allowance per failed part; the expansion limit is unchanged.
- **Explained, unchanged (encryption and damaged records).** All six public `.xls` RC4 v1.1 FilePass verifiers reject the default password, cross-checked with a synthetic positive and wrong-password control. The CryptoAPI sample has a different password and the XOR sample's verifier is not the default's. Encrypted ODS packages remain unsupported. The other binary refusals include oversized compound streams, BoundSheet8 offsets without a BOF, and truncated records.
- **Reader-cause candidate, unmeasured.** A public `.xlsb` test workbook has three 40-byte BrtBundleSh records whose `iTabID` fields read as zero. [MS-XLSB] 2.4.316 requires 1–65535; its relationship and sheet-name fields are variable length, so 40 bytes alone is not wrong. Reading the later fields from the spec offsets does not produce valid strings either. The pinned reader's refusal is consistent with the published format. Measure whether Excel opens, repairs or refuses the file before routing it as a compatibility cause.
- No visual gate: `display` output changes only for files that failed to open before.

### Integration audit

`gridcraft-cli check` reads the decrypted package when a workbook opens with the default password: the relationship comparison, the producer, the `<calcPr>` cache-trust settings, the kept-text lookup and the locale reread all use it. The encryption wrapper is not a ZIP package, so these previously saw nothing: the relationship comparison was skipped, and the cache trust came from an unknown producer with default calculation settings. A decrypted XLSB is still a format conversion, not a SpreadsheetML relationship comparison.
Extra BIFF streams in the outer container do not contribute producer or calculation settings to the decrypted workbook.

## X100 — One sheet-name rule

Behaviour reference: [MS-XLS] 2.4.28 BoundSheet8 `stName`, [MS-XLSB] 2.4.316 BrtBundleSh `strName`, [MS-OI29500] [§18.2.19](https://learn.microsoft.com/en-us/openspecs/office_standards/ms-oi29500/ebf12ea5-2bb4-4af5-ab26-563f22d3f895) a and d, ISO/IEC 29500-1 §18.17 (sheet-name characters) and §18.2.19 (`name` is an `ST_Xstring`), [XML 1.0](https://www.w3.org/TR/xml/) §§2.2, 2.11 and 3.3.3, and Microsoft's "Rename a worksheet" for `History`. No Excel measurement.

- **The rule.** A sheet name is 1–31 characters, excludes `: \ / ? * [ ]`, and cannot begin or end with an apostrophe. The binary formats explicitly exclude NUL and ETX. GridCraft rejects all C0 characters (U+0000–U+001F) and U+FFFE/U+FFFF: XML 1.0 §2.2 excludes them except TAB/LF/CR, §2.11 normalizes line endings, and §3.3.3 normalizes literal attribute whitespace. `ST_Xstring` protects the name attribute, but references written to XML can lose or change these characters and silently target a different sheet. This is a GridCraft round-trip rule, not a claim about what Excel accepts. Names are unique after ASCII case folding; [MS-OI29500] §18.2.19 d calls for case-insensitive uniqueness in any locale, but non-ASCII folding is out of scope. Only interactive names reserve `History`.
- **Length unit.** The 31 limit counts UTF-16 code units (not Unicode scalars) in every path: [MS-XLS] §2.4.28 BoundSheet8 `stName` uses `ShortXLUnicodeString.cch`, and [MS-XLSB] §§2.4.316 and 2.5.169 use `XLWideString.cchCharacters` (byte count divided by two). Repair truncates before, never within, a surrogate pair. Excel UI/XLSX acceptance of 16 supplementary characters is unmeasured.
- **Commands and save.** Create, rename and the analysis tools' new-sheet path refuse these names with the model's message. The XLSX writer uses the same rule and refuses duplicates. A CSV, TSV or web page derives its sheet name through the shared character rule.
- **Readers.** Drop the forbidden characters and end apostrophes, cut to the 31-unit budget, and use `Sheet<n>` for an empty result or a numbered suffix to avoid collisions. Reserve allowed stored names before allocating repairs. Warn once for repairs. XLSX, ODS and GridCraft JSON rename later duplicates; the binary readers refuse duplicate stored worksheet names. ODS translates formulas through its original-to-final name map; JSON repairs before exposing the workbook.
- **Skipped binary tabs.** As before, `.xls` and `.xlsb` do not write unmodeled chart, dialog and macro sheets. XLSB reserves their stored names before allocating any worksheet repair. The pinned BIFF `.xls` API reports skipped sheet types, not their names; a repair can still take a skipped name in that format. Reserving those names awaits the reader exposing that metadata.
- **XLSX references.** Decode `sheet@name` as `ST_Xstring`. A reference prefers the logical name (including one that will be repaired); only if it does not match does the reader try the stored escaped spelling. This keeps literal `_xHHHH_` names and references stable across our own save/reopen without decoding arbitrary formula text (the X95 gap remains). For a colon qualifier, use the sheet or 3-D span when only one interpretation resolves; if both resolve, replace that reference with `#REF!` and warn once per ambiguous qualifier. Linked workbook references are not retargeted. Apply the same reference rewrite to formulas, defined names, conditional formatting, validations, modeled chart series and PivotTable sources before choosing whether to use PivotChart series caches.
- An XLSX qualifier that names no sheet keeps its existing behavior without a new warning. The `[digits]` external reference grammar and the X96 binary guard are unchanged.
- **Kept XLSX content.** Kept tabs share the name namespace and repair policy; their scoped defined names follow repairs. A kept chart part's `c:f` qualifiers are patched without rewriting the rest of the part (ECMA-376 Part 1 §21.2.2.65), so its cache and other bytes survive save/reopen. If a chart reference cannot be patched safely, the original part is unchanged and the warning identifies the kept sheet left out on save. Dialog VML, XLM macro-sheet cells, VBA and Python `xl()` references stay untouched; if any are present, the repair warning says so. After saving, those opaque references can still name a tab that no longer exists. A user rename reuses the same chart patcher since X102 (below).
- **Follow-up: kept tabs and interactive naming.** Closed by X102: interactive create and rename refuse a kept tab's name, every generated name skips kept tabs, and a user rename patches kept charts' `c:f` qualifiers. The writer's drop-and-warn stays as the backstop for collisions already in a workbook.
- **No visual gate.** No renderer or display schema changed. Workbook sheet labels and reference results can change on the repairs described above.

## X97 — Kept drawing objects

- **Model ownership.** Add `DrawingRef::Opaque` and an in-memory `Sheet` collection of `OpaqueDrawing` values. Each value holds a workbook-unique object ID, the regular anchor, an original object fragment with its namespace bindings, and a shared immutable package closure. It participates in drawing file, name, order, and group mappings. It has no `ObjKind` and is not drawn, selectable, or editable. Structural edits apply the same anchor geometry rules as for pictures. No visual gate: `display` output is unchanged.
- **Import (`drawing`, `passthrough`).** Keep only diagram graphic frames with `dgm:relIds` and pictures with an external `r:link` and no `r:embed`. Retain the qualified object byte span and the namespaces in scope at that span. Follow only referenced drawing relationships and the parts reachable through them; for SmartArt also follow the data part's `dsp:dataModelExt/@relId` back to an internal diagram-drawing relationship on the source drawing. Use the package read limits; warn and do not install a partial object if the closure cannot be read, and give back the read allowance a dropped object used. Never open an external target. In a Strict package the fragment, the parts and the relationship types are renamed to Transitional like all other kept content (GridCraft writes Transitional packages); that renaming is the only change to the kept bytes. The control stand-in `KeptProxies` path is unchanged.
- **Package references.** ECMA-376 Part 1 §21.4.2.19 (`relIds`) identifies the four diagram parts. The [Microsoft DrawingML extension](https://learn.microsoft.com/en-us/openspecs/office_standards/ms-odrawxml/66cc6c59-45c6-438e-82ba-7d67de771f68) describes the cached layout identifier; the [part enumeration](https://learn.microsoft.com/en-us/openspecs/office_standards/ms-odrawxml/ec96c9e0-757a-4f24-9725-c52d3c34e310) specifies its relationship from the worksheet drawing and allows image and hyperlink relationships. A fragment-only internal hyperlink is kept as written; it is not the path of a ZIP part to read.
- **Save (`sheet_write`, `drawing`).** Reserve opaque drawing relationship IDs before generating writer-owned IDs. Kept IDs and external target strings are unchanged. Retarget internal relationships to the allocated part names, preserving the related part bytes and content types. Rewrite only the object ID and placement or group transform that the model owns. Emit only the closure of live objects.
- **Sheet lifecycle (`engine`).** Sheet copy remaps object IDs, group and order keys, with new package part names on save. Sheet deletion removes the objects and their package closure. Sharing immutable bytes in memory does not share destination part names.
- **GridCraft JSON.** Opaque drawings and their package data are not read or written, like other kept XLSX content. Groups still work with their surviving members; writing XLSX skips references to the drawings JSON dropped.
- **Regression checks.** Exercise a grouped diagram among editable objects, relationship ID pressure, the diagram backlink, anchor edits, a group laid out again around a diagram member, repeated save/reopen, and sheet copy/delete. Follow relationships rather than assuming writer-generated part names. Exercise a link-only picture separately, including the preserved external target and the absence of an embedded copy, a Strict diagram, and a dropped diagram's read allowance.

## X98 — Drawing fidelity in `check`

- **Package audit.** A drawing's named diagram-data relationship can name a cached diagram drawing back on the same owner. The unqualified `relId` on the `dataModelExt` element in the Microsoft 2008 diagram namespace is such a reference ([MS-ODRAWXML `CT_DataModelExtBlock`](https://learn.microsoft.com/en-us/openspecs/office_standards/ms-odrawxml/66cc6c59-45c6-438e-82ba-7d67de771f68), [Diagram Layout](https://learn.microsoft.com/en-us/openspecs/office_standards/ms-odrawxml/ec96c9e0-757a-4f24-9725-c52d3c34e310)). The ID names only the owner's internal `diagramDrawing` relationship; identical strings in other parts or attributes do not make that relationship live.
  The public package scan found that one reference pattern (17 occurrences in seven workbooks), and no other candidates that did not resolve locally. The scan parsed 29,286 parts in 7,347 packages with drawing, chart or diagram XML; 21 packages and four parts were unreadable by the scan.
- **Model (`drawings`).** Compare the reopened objects within paired sheets in drawing order, distinguishing shapes, pictures, groups and kept objects. Shapes and pictures compare their whole model values except identity (pictures compare encoded bytes). Group references become positions in that drawing, including member order; input-only layout caches are not document data. Kept drawings compare placement and order here, not opaque package bytes. Modelled controls compare their model values; kept control stand-ins compare their anchor sequence independently of regenerated object and relationship IDs.
- **Markup (six `drawingXml` categories).** Compare sheet drawing objects by kind and anchor, with drawing order to disambiguate and to pair across anchor rounding. Compare group members separately. `drawingGeometry` compares preset and adjustments or custom geometry; `drawingFill` compares fill kind and solid colour (including transforms); `drawingLine` compares line properties; `drawingEffects` compares effects and 3-D elements; `drawingText` compares paragraph/run structure, later run formatting, the first run's properties the model does not keep (everything but size, bold, italic, Latin typeface, solid fill, outline and shadow), body properties and bullets; `drawingOther` covers remaining object, shape-property, text-body and style children, including extension URIs. These measure properties, not pixel output or chart internals. IDs (`cNvPr@id`, connection IDs, relationship IDs, `a14:compatExt@spid`, `a16:creationId`) and anchor coordinates are not markup losses. Namespace aliases, attribute order and documented ECMA-376 defaults are not differences: schema defaults, the values the text of §20.1.2.2.24 (`ln`), §21.1.2.2.7 (`pPr`) and §21.1.2.3.9 (run properties) says an omitted attribute implies, and empty lock elements (every `CT_*Locking` attribute defaults to false). An element present with default values and an absent element otherwise still differ (for example an empty `headEnd`, `srcRect`, or a `noFill` dropped from a shape without `style`).
  An explicit text default is ignored only if the nearest applicable declaration in the same text body is also the default, or there is no such declaration. Field properties inherit from their enclosing paragraph; the paragraph inherits from its list level and then the list default. An invalid paragraph level selects no level-specific style. The formatting run is the first regular run or field with `rPr`, across paragraphs, matching the reader. Only the known, ID-only creation extension is ignored; other extension URIs and additional metadata are still compared.
- **Scope.** All seven categories are non-gating. If reading a drawing exceeds an audit limit, markup comparisons are not graded and the reason is reported. No change to workbook reading, writing, or `display`; no visual gate.

## X99 — Scenario and consolidation PivotTable sources

- **Model.** `PivotTable::cached: Option<PivotCachedSource>` holds a source that isn't a worksheet list: `PivotCacheKind::Consolidation(PivotConsolidation { auto_page, pages, ranges })` (ECMA-376 Part 1 §18.10.1.21 `consolidation`, §18.10.1.77 `rangeSet`) or `PivotCacheKind::Scenario` (`cacheSource type="scenario"`), plus the cache fields (name and shared items, in file order) and the records (`None` when the file had `saveData="0"`). `source` stays empty for such a PivotTable. Each range's text is written like a worksheet source (`Data!$A$1:$B$3`, a defined name, `Data!name`).
- **Read (`xlsx::pivot::read`).** Both types read cache fields and any records (`<x v>` resolves to its field's shared item). Declared counts are checked against the data, never used to allocate, and records are limited to two million cells. External ranges, grouped or calculated fields, invalid records and missing shared items leave the report as plain cells with a warning. Neither evidence workbook has grouped or calculated fields.
- **Write (`xlsx::pivot::write`).** Both types keep their source and fields, the `refreshOnLoad`, `enableRefresh`, `saveData`, `invalid`, `missingItemsLimit` and `upgradeOnRefresh` options, field number formats, shared item flags and bounds, and typed records, including dates distinct from numbers with the same serial. The worksheet-source writer's producer and extension conventions apply. A consolidation range that no longer resolves drops that PivotTable with the same warning as a missing worksheet source.
- **References.** Consolidation ranges go through `Workbook::rewrite_references` with PivotTable sources, so they follow sheet rename/move and row/column insert/delete; the name walk on save treats them as anchors too.
- **X100 integration (Batch 17).** On XLSX import, explicit `rangeSet@sheet` and `worksheetSource@sheet` attributes go through `resolve_pivot_sheet`. It decodes the stored `ST_Xstring` once and maps the logical name to its final name after repair. A direct range and a sheet-scoped name share that result; a cell range without a sheet uses the report's final sheet name. Since the PivotTable sources already hold final names, the import qualifier rewrite skips them but still rewrites ordinary formulas and defined names. For example, a tab stored as `Jan:Feb` is repaired to `JanFeb` even when tabs `Jan` and `Feb` exist; a tab repaired to `_x0041_` is not mistaken for the stored spelling of a different tab, `A`. Engine edits still rewrite PivotTable sources and consolidation ranges.
- **Refresh (engine `pivot::cached`).** Microsoft's [Consolidate multiple worksheets into one PivotTable](https://support.microsoft.com/en-us/office/consolidate-multiple-worksheets-into-one-pivottable-3ae257d2-ca94-49ff-a481-e9fc8adeeeb5) specifies the cross-tab layout and the Row, Column, Value and page fields. The evidence caches give the record order: range, then row, then column. Explicit Refresh reads the ranges only for text labels, numeric values and user page fields; ambiguous cells or automatic page fields leave the report and its cached records alone and give the reason. Layout changes use only the saved or last refreshed records. Scenario Refresh is refused; Microsoft's [scenario report documentation](https://support.microsoft.com/en-US/Excel/switch-between-various-sets-of-values-by-using-scenarios) describes generating a new report, not a manual refresh. Both public scenario reports have `saveData="0"`, so layout changes also refuse, rather than guessing records from shared items or report cells. Change Data Source refuses both types.
- **Display.** Opening either report leaves its stored values and styles unchanged, even if `refreshOnLoad` is set. A successful Refresh or layout edit can render new output; the open-only `display` result has no visual change.
- **Existing writer limit.** As for worksheet-source PivotTables, GridCraft writes the sheet cells and field/page configuration, but does not emit the `rowItems` or `colItems` report item grids.
- **Shared item identity.** The cache and records distinguish numbers from text and dates, but the common PivotTable layout model stores filters and manual order as labels. Two differently typed items with the same label (such as number `25` and text `"25"`) cannot be hidden or ordered independently. This is a shared layout-model limit, not a cache-value conversion.
- **Open decisions (Excel probes).** (1) Scenario Refresh: in Excel, open a scenario PivotTable report, edit a scenario's values in Scenario Manager, then click Refresh. The result shows whether Excel re-reads the sheet's scenarios, keeps the cache or refuses. The options are to keep the refusal, to rebuild the records from `load_scenarios` (changing cells applied, result cells recalculated), or to rebuild only names and users. (2) Consolidation cells outside the documented rule: refresh a consolidation whose ranges hold a blank, text, logical and error value cell and a numeric label, and one made with "Create a single page field for me". Compare the records saved in `pivotCacheRecords` and the items of `Page1`.
- **Known limitation: dates after a layout edit.** A Scenario or Consolidation cache whose items are typed dates (`<d>`) and whose field saves no number format shows the serial number after a layout edit (for example `45292` under General for 2024-01-01), because `crates/engine/src/pivot/cached.rs:124-125` defaults the format and doesn't pass the item's date identity to the renderer. The date itself survives in the cache on save. Neither public evidence workbook has typed dates in these caches; a synthetic consolidation cache reproduces it. The fix waits for an Excel measurement: lay out such a report again in Excel and record the label and number format it shows, plus a second cache holding both `<d>` and `<n>` for serial 45292 so that a date fallback doesn't relabel the number.

## X102 — A rename or repair reaches everything that names the sheet

Behaviour reference: ISO/IEC 29500-1 §18.2.19 and [MS-OI29500] §18.2.19 d (sheet names are unique across sheet types), ECMA-376 Part 1 §18.10.1.95 (`worksheetSource@name`, `@sheet`), §21.2.2.65 (`c:f`). No Excel measurement.

- **Kept PivotTables over a named source.** A sheet rename now rewrites, for each kept PivotTable whose `Data!rData` source it renamed, the kept table's source text and its cache's `worksheetSource@sheet` (patched in place as an `ST_Xstring`, the rest of the cache byte for byte; `rename_kept_pivot_sources` in `crates/xlsx/src/passthrough/pivots.rs`). A source bound to a definition keeps that binding under the new text, so a shared cache over a workbook-level or sheet-scoped name, given by a range or by a formula (`OFFSET(…)`), saves through the kept path under the new name after rename, undo, redo and move; modelled (edited) PivotTables over the same name save `name="rData"` and reopen to the same data. Before, the save dropped both PivotTables with `its source "Src!rData" can't be found`. Deleting the sheet drops them with the existing `was not saved` warning, as for a worksheet source. `crates/engine/src/cmd/sheet/tabs.rs` now re-points only a binding whose text went stale.
- **Kept tabs and user names.** `Workbook::tab_name_taken` checks worksheets and kept chart, dialog, macro and module tabs (ASCII case folding, as X100). `check_sheet_name` uses it: `home.insertSheet`, `sheet.rename`, and the Analysis ToolPak's `newSheet` reject the name with the existing "That name is already taken." message. CSV and table import reject the candidate at insert and retry with a generated name. Generated names use the kept-aware check: `next_sheet_name` (default insert, new-workbook sheets, Analysis ToolPak, Forecast Sheet, PivotTable and Show Details sheets, CSV/table import fallback), solver reports and scenario summaries. Sheet copies already skipped kept names. The writer's drop-and-warn remains the backstop.
- **Kept charts follow a user rename.** `sheet.rename` runs X100's `c:f` patcher over kept chart parts that name the old sheet (`rename_kept_chart_refs`, `crates/xlsx/src/passthrough/names.rs`), quoted or not. Undo and redo restore the parts with the workbook. A part that can't be patched is left as read; the writer warns and omits a kept chart tab if its series names a sheet that is no longer present. [MS-OI29500, Chart formulas](https://learn.microsoft.com/en-us/openspecs/office_standards/ms-oi29500/a7f5e690-608d-4293-affb-cbe334eb4b62) calls sheet-qualified references in chart formulas 3-D references. This does not mean the formula spans multiple sheets. GridCraft's writer currently omits kept chart tabs whose `c:f` uses a multi-sheet span such as `Sheet1:Sheet3!$A$1`; whether Excel accepts a span in a series has not been measured.
- **References to names created by repair.** A reference to a sheet the file never named (for example `Sheet1 (2)` before repair of a duplicate `Sheet1`) must not bind to a different sheet. XLSX, `.xls`, XLSB and GridCraft JSON replace those formula references with `#REF!` (`#NAME?` for a sheet-qualified defined name), with one warning per file. ODS keeps the saved value for such formulas, including Excel-syntax formulas. Kept XLSX charts get `#REF!` in just the affected formula elements and keep their caches. A PivotTable whose cache explicitly names a sheet missing before repair stays as plain cells with a warning. References to names as stored still follow their repairs.
- **Not done here.** Non-ASCII case folding of tab names still waits on an Excel measurement (X100). Opaque references in dialog VML, XLM macro sheets, VBA and Python `xl()` still aren't rewritten by a rename.
- **No visual gate.** No renderer or display schema changed.

## X101 — Drawing model round trips

- **Diagnostics.** `gridcraft-cli check` identifies the changed fields on an object in a `drawings` example. This is still one difference per object, not one per field. Object IDs are still normalized and the example limit is unchanged.
- **Shapes and pictures.** The DrawingML writer keeps supported theme color bindings (`schemeClr`, `lumMod`, `lumOff`, ECMA-376 Part 1 §20.1.2.3), including ink outlines and the frame color of equations. It writes explicit shape text alignment and direction when there is no caption, and doesn't turn an absent vertical anchor into explicit top alignment (`bodyPr`, `pPr`, `endParaRPr`, Part 1 §21.1.2). The reader uses the first paragraph's `endParaRPr` (§21.1.2.2.3) as the run format only when the entire body has no text runs or fields, since paragraph-end properties describe only text added at the end. For pictures it prefers a recognized package media type (Part 2, Content Types), then a recognized filename extension, then a PNG, JPEG or GIF byte signature.
- **Form controls.** The worksheet's control name, control properties, legacy VML shape, and DrawingML proxy have distinct roles. A proxy identified by `compatExt/@spid` ([MS-ODRAWXML], `compatExt`) is not a second editable shape. The reader resolves the explicit `controlPr` anchor before falling back to VML, keeps the imported markers through open-time row sizing, and discards the old markers when an edit changes placement. The writer doesn't add a control name where there was none, and reading a checkbox resolves its implicit lock and automatic paint settings to the same values as its generated representation. `Max` and `Page` in VML are scroll or spinner properties, not drop-down list navigation settings (Part 4 §14.4.2, `Max` and `Page`).
- **Display.** Yes, open-only `display --json` can change: form-control anchors are evaluated over the rows fitted on open. `display` does not report picture MIME types, shape paint, or shape text placement.
- **Needs the drawing model.** `ShapeKind::Arrow` cannot carry the independent DrawingML line ends (`headEnd` and `tailEnd`, including `type`, `w`, `len`) or the original block-arrow preset. A hidden arrow outline does not get invented end markup on save. Kept source and typed line ends are separate drawing-model work (D2 and D5).
- **Automatic arrow outlines (lead ruling).** The reader can return `Color::Auto` when `a:ln` has no supported fill of its own, including when the colour comes from the shape style's `lnRef` (Part 1 §20.1.4.2.19). The writer does not preserve `xdr:style` for these arrows. It keeps writing explicit black as on the base rather than risk an invisible outline in Excel. The 40 files / 198 `shape.line` differences remain until the planned D4 style-reference work (`lnRef`). Lines and rectangles keep the base behavior (no `a:ln` for an automatic outline). Pending Excel probe: compare the appearance of a public style-coloured arrow after saving with and without the explicit black fill.
