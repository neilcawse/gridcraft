# GridCraft parity fork

GeoSheet builds from this fork of storytold/GridCraft. The hand-off combines upstream
[`v0.20.0`](https://github.com/storytold/gridcraft/tree/v0.20.0) (`fc9fd456`) with the fork's
Excel-parity work. Upstream was merged, not rebased; the hand-off keeps both histories. See the
[integration notes](docs/parity/INTEGRATION_NOTES.md#upstream-sync-gridcraft-v0200)
for the merge and its behavioral resolutions.

Identify the hand-off by the `parity-0.20.0-r1` tag and the web ZIP's SHA-256 published in
the tag annotation. Compare that checksum before replacing an existing artifact. The workspace
crates and web app are still version `0.20.0`, and `gridcraft-web-0.20.0.zip` is also the
upstream artifact name. Neither the version string nor the filename distinguishes the fork.

On the integration branch, the parity hand-off and the IT-38579 fixes are merged alongside the
large-workbook, pagination and web host work. The tag and its checksum still identify the original
parity hand-off, not a ZIP rebuilt from `integrated`. Use the exact integration commit and the
checksum of the rebuilt ZIP to identify that artifact.

## What differs from upstream

| Area | Behavior at this hand-off | Details |
| --- | --- | --- |
| Calculation and functions | Text-to-number coercion uses the calculation locale; formula literals remain invariant. XLSX worksheet transition evaluation changes arithmetic and comparison coercion; unary plus preserves the underlying value type. Whole-column criteria can count blanks beyond stored cells. Local `VLOOKUP`/`HLOOKUP` distinguish an error in the index expression from an error read from the index cell. Newer built-in spellings and explicit prefixes distinguish built-ins from same-named workbook or sheet `LAMBDA`s. | [Calculation locale](docs/parity/INTEGRATION_NOTES.md#x06--calculation-locale), [coercion and transition evaluation](docs/parity/coercion-triage.md), [lookup and criteria rules](docs/parity/INTEGRATION_NOTES.md#x14bx38-integration-wipintegration-x38), [call resolution](docs/parity/INTEGRATION_NOTES.md#x42--newer-function-calls-that-share-a-workbook-lambdas-name) |
| XLSX family (`.xlsx`, `.xlsm`, `.xltx`, `.xltm`) | Broader pass-through of package metadata, including phonetics, rich errors, custom views and properties, and external links. The writer preserves imported formula-bar spelling when it still parses back to the same formula, including supported spill-anchor spellings. It keeps a distinct, nonconflicting table `name`, while formulas and UI use `displayName`. Bounded worksheet reads can recover surviving content from more than one damaged worksheet and warn about losses; oversize parts remain errors. | [XLSX pass-through](docs/parity/INTEGRATION_NOTES.md#x01--xlsx-pass-through-and-rich-metadata), [bounded recovery](docs/parity/INTEGRATION_NOTES.md#bounded-worksheet-zip-recovery), [formula spelling](docs/parity/INTEGRATION_NOTES.md#xlsx-save-formula-spelling-x77), [spill anchors](docs/parity/INTEGRATION_NOTES.md#xlsx-spill-anchor-spelling-x78), [table names](docs/parity/INTEGRATION_NOTES.md#xlsx-table-names-and-display-names), [remaining losses](docs/gaps.md) |
| BIFF8 `.xls` | Relative parts of imported defined names wrap on the 65,536-row by 256-column legacy grid, not the rest of the worksheet. Saving to XLSX projects those offsets onto the modern grid and warns about changed or unverifiable uses. The importer reads cell formats and supported validation; charts, pictures and comments are not imported. Its flattened number-format strings cannot distinguish the literal `m/d/yyyy` or `m/d/yyyy h:mm` from their built-in equivalents. No `.xls` writer. | [Legacy names](docs/parity/INTEGRATION_NOTES.md#x60--xls-names-on-the-compatibility-mode-grid), [regional dates and the XLS limit](docs/parity/INTEGRATION_NOTES.md#xlsx-regional-built-in-dates), [remaining BIFF gaps](docs/gaps.md) |
| `.xlsb` | The upstream worksheet import remains: values and saved results, supported formulas and names, without source formatting. There is no `.xlsb` writer; use XLSX to save. | [XLSB import](docs/xlsb-import.md), [integration notes](docs/parity/INTEGRATION_NOTES.md#x02--odsfods-imports) |
| `.ods` and `.fods` | The fork replaces upstream's data-only ODS import with a richer reader for zipped and flat OpenDocument spreadsheets, with translated OpenFormula, named ranges, supported cell styles and sheet layout. Formulas that cannot be translated safely keep their saved results, with warnings. This is import only: charts, images, comments, conditional formatting and validation are not preserved, and there is no ODS or FODS writer. | [ODS/FODS integration](docs/parity/INTEGRATION_NOTES.md#x02--odsfods-imports), [translation and limits](docs/ods-import.md) |
| Display and formatting | Built-in date formats follow the display region. The Mac worksheet profile uses last-column defaults when applicable and revised wrapped-text and single-row merge AutoFit. Grid General fit accounts for glyph advances; an explicit blank can override a row or column style. XLSX major/minor fonts follow the theme, and conditional font rules can explicitly reset font properties. | [Regional dates](docs/parity/INTEGRATION_NOTES.md#xlsx-regional-built-in-dates), [Mac AutoFit](docs/parity/INTEGRATION_NOTES.md#x68--mac-row-autofit-wrapped-text-merged-cells-and-the-floor), [sheet defaults](docs/parity/INTEGRATION_NOTES.md#x67--sheet-defaults-from-the-last-column), [number fit](docs/parity/INTEGRATION_NOTES.md#x69--number-format-alignment-and-fit), [explicit blanks](docs/parity/INTEGRATION_NOTES.md#explicit-blank-cell-formatting), [theme fonts](docs/parity/INTEGRATION_NOTES.md#theme-fonts-and-differential-colours), [conditional resets](docs/parity/INTEGRATION_NOTES.md#x82--conditional-font-resets) |
| Filters and slicers | The filter popup lists, sorts, applies and clears the filter that owns the clicked header. Table totals are outside the table's filter, and table slicers are written back to XLSX. The fork retains upstream's trimmed, Unicode case-folded checklist matching and uses effective formatting, including conditional number formats, for its identities. See the storage rules below before consuming or modifying saved selections. | [Table slicers](docs/parity/INTEGRATION_NOTES.md#x19--xlsx-table-slicers), [totals](docs/parity/INTEGRATION_NOTES.md#x26--keep-table-totals-visible-during-filtering), [popup ownership](docs/parity/INTEGRATION_NOTES.md#x50--filter-menu-apply-and-clear-change-only-the-owning-filter), [merge rules for identities](docs/parity/INTEGRATION_NOTES.md#semantic-resolutions) |
| Charts | The fork combines its chart-area fill and stroke, per-point bar styling and number-format handling with upstream's styles 1 and 9 defaults. Chart annotations import as editable worksheet objects. When the chart and the annotation objects are unchanged, the annotations can be saved with the chart without duplicating the worksheet objects; edits or chart deletion can leave them as worksheet objects instead. Regenerating an edited chart does not preserve every source option. | [Chart merge](docs/parity/INTEGRATION_NOTES.md#conflicts), [annotation save rules](docs/parity/INTEGRATION_NOTES.md#xlsx-chart-annotations-drawing-links-and-external-pivots), [chart formats and gaps](docs/chart-parity.md) |
| UI and editing | Whole-line paste can carry line formatting and outline levels. Sheet copy keeps tables, gives copied tabs a numbered suffix, and retargets structured cell references to the copied tables. Typed structured references without a table name bind inside their table and are refused outside a table. Sort leaves hidden and zero-size lines in place; it does not sort outline groups as units. The copy/cut marquee remains on its source sheet. | [Paste](docs/parity/INTEGRATION_NOTES.md#x25--whole-row-and-whole-column-paste), [outlines](docs/parity/INTEGRATION_NOTES.md#x44--whole-line-paste-carries-outline-levels), [table copy](docs/parity/INTEGRATION_NOTES.md#x23--sheet-copy-keeps-tables), [tab names](docs/parity/INTEGRATION_NOTES.md#x43--increment-numbered-copy-tabs-preserve-inherited-local-table-bindings), [structured references](docs/parity/INTEGRATION_NOTES.md#x46--typed-bare-structured-references-outside-every-table), [sort](docs/parity/INTEGRATION_NOTES.md#x48--sort-leaves-hidden-rows-and-columns-in-place), [marquee](docs/parity/INTEGRATION_NOTES.md#x52--copy-and-cut-marquee-stays-on-its-source-sheet) |
| CLI | The fork extends `check` with producer-aware cached-result comparisons, locale and legacy retries, per-cell diagnostics and an owner-aware XLSX relationship audit. `formulaSpelling` is a non-gating round-trip category. The fork adds `display --json`, a read-only version 1 dump of raw values, rendered text, effective formatting, rich-text runs, dimensions and drawings. `text` is the layout string, not a screenshot; widths and overflow may depend on available fonts. | [`check`](docs/cli.md#check), [`display`](docs/cli.md#display), [audit integration](docs/parity/INTEGRATION_NOTES.md#x08--producer-specific-workbook-audit) |
| Warnings | A successful open can still be lossy. The app surfaces open warnings, including in web embedding; CLI import warnings go to stderr, separate from structured stdout. XLSX recovery warnings name confirmed losses and distinguish possible ones when the worksheet cannot be read in full. Save can warn separately, for example when it repairs table names or skips slicers with an invalid source. | [Open warnings](docs/parity/INTEGRATION_NOTES.md#x73--open-warnings-name-what-is-dropped), [table repairs](docs/parity/INTEGRATION_NOTES.md#x17--xlsx-table-name-collisions), [save warnings](docs/parity/INTEGRATION_NOTES.md#xlsx-chart-annotations-drawing-links-and-external-pivots), [CLI](docs/cli.md) |

### Host integration details

- **Display region is separate from UI language.** Desktop uses the system formatting
  region (with `--region TAG` as an override); the browser uses its formatting locale,
  which can differ from the OS Region. Set `?region=TAG` on the web editor URL to override
  it. XLSX built-ins 14 and 22 use the regional short date and short date plus time,
  respectively; for `en-CA` those are `yyyy-mm-dd` and `yyyy-mm-dd h:mm` (24-hour).
  Raw numbers, saved built-in IDs and literal XLSX format codes do not change.
  Print and app PDF use the display region. Data exports and headless commands default
  to `en-US`; use the documented export `region` parameter or CLI `--region TAG` when
  needed. In `display --json`, `number_format` reports the stable code, not a regional
  rewrite. See [regional dates](docs/parity/INTEGRATION_NOTES.md#xlsx-regional-built-in-dates)
  and [CLI region options](docs/cli.md#gridcraft-cli).
- **Filter labels are not stable identifiers.** Checklist labels and their plain XLSX
  `<filter val>` values use regional display, but their typed identities use the effective
  `en-US` formatted result. Table slicers show regional labels but store stable tile keys
  (the tile's effective `en-US` formatted text) for their selections and plain
  `<filter val>` values; pass the key to `slicer.toggle`. For a table slicer it tries a key
  before a label and rejects ambiguous matches. Preserve the typed
  identities in the AutoFilter extension when preserving GridCraft selections; Excel
  ignores the extension and reads the ordinary values. Identities need not match
  upstream v0.20.0 if a conditional format changes the display, because upstream
  uses the base format for that identity. A legacy plain value without an identity
  first matches regional display or raw values. Only if that individual value matches
  **no** row in its own criterion's range does it try the default-region formatted
  result. A regional match wins over an `en-US` interpretation pointing to another row.
  See the [filter and slicer merge resolutions](docs/parity/INTEGRATION_NOTES.md#semantic-resolutions).
- **Rich text is formatting on a plain text value.** XLSX shared and inline runs stay
  attached to the cell and save as rich shared strings. The grid paints the runs, and
  `display --json` includes an optional `runs` field with their effective fonts.
  Formulas, sort, Find and CSV see the plain text. Ordinary copy and paste carry the runs;
  replacing the text, even with the same text, or pasting values drops them. Print and
  PDF use the cell font without the runs; superscript/subscript are stored but are not
  painted above/below the baseline. See [rich-text runs](docs/parity/INTEGRATION_NOTES.md#rich-text-runs-x80)
  and [`display`](docs/cli.md#display).
- **Web host messages.** In host mode (`?host=parent` or `data-host="page"`), a workbook Save
  arrives as `gridcraft:save` with `saveAs: false` and Save As with `saveAs: true`; exports such
  as PDF have `export: true` and `saveAs: false`. Upstream v0.20.0 always sends `saveAs: false`.
  `window.gridcraft` is installed before the app announces `gridcraft:ready`, so a ready
  handler can call it at once. See the [hosting guide](packaging/web/README.md) shipped as
  `HOSTING.md` in the ZIP.

### Rust API

Code that links the crates directly, rather than embedding the web build, also sees API changes.
Among them: `gridcraft_engine::io::save_file_bytes` returns the bytes with the save warnings;
`NumFmt` is an enum with a literal-code variant and a regional built-in date variant (use
`as_str()` for the stable code or `display_code(region)` for the displayed one);
`Session::with_region` and `Session::with_display_region` choose the region; and the filter and
slicer helpers return labelled choices and tiles with stable keys. Diff the public items against
`fc9fd456` when upgrading such code.

### Known limits

A clean GridCraft round trip is not proof that Excel will open every saved file without
repair or render it the same way. OLAP slicers, timelines, some unmodelled XLSX extensions
and chart options still do not survive all edits and saves. Recalculation is single-threaded;
large or damaged workbooks can still hit limits. XLSX encrypted input can be opened with
its password where supported but cannot be saved encrypted. Font coverage and shaping
vary by platform. GridCraft JSON workbooks (`.json`, `.scjson`) written by this fork can hold
fields upstream v0.20.0 does not read; for example, a built-in date format is written as
`{"builtin": …}` where upstream expects a format string. Use XLSX to exchange workbooks with
upstream builds. See [known gaps](docs/gaps.md), the format limits above and the
[inherited UI test exceptions](#validation-gates) below.

## Syncing with upstream

1. Fetch the chosen upstream release ref. Start a sync branch from the current parity
   integration head and verify the release SHA before merging it with
   `git merge --no-ff <verified-upstream-sha>`. Keep both parents; don't rebase, squash
   or rewrite the published history.
2. Keep both sides' intent. Review files edited by both sides even when Git merges
   them without a textual conflict. Use tests and corpus evidence for behavior that
   both sides changed. Record every semantic resolution with the file, line and reason in
   [`docs/parity/INTEGRATION_NOTES.md`](docs/parity/INTEGRATION_NOTES.md). If the
   behaviors are incompatible and the evidence doesn't settle the choice, raise
   `NEEDS DECISION` rather than silently dropping either behavior.
3. Run the gates on the merged head. For an upstream test that fails after the merge,
   run it on both parents to classify it. Fix a merge error; if a test needs to change
   for a deliberate parity difference, change it in a separate commit and explain why
   in the notes. Attribute every corpus regression to a merge error (and fix it) or
   a specific, intended upstream commit. Don't accept an upstream regression silently.
4. Push the sync branch only to the parity fork's designated writable remote, never
   to the upstream repository or the public mirror. Get an independent review of the exact
   head before advancing the integration branch.

### Validation gates

Run the upstream CI gate as well as the explicit sync checks:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --no-fail-fast
cargo xtask layers
cargo xtask wasm
cargo xtask ci
cargo build --release -p gridcraft-cli
packaging/web/package.sh
```

Record workspace results per crate. Run all tests, including these three inherited
`gridcraft-ui-egui` failures allowed at this hand-off:

- `caret_after_typing_arabic_is_drawn_at_its_left_end`
- `interaction::column_autocomplete_folds_case_beyond_ascii`
- `interaction::language_switch_renders_the_ribbon_and_persists`

The latter two pass in a build with the optional craft-fonts checkout at
`b076417b5880bd4154bd22f00695b1d28c6bea83`, the ref upstream's CI and release workflows use;
the Arabic caret failure remains with it. See the [inherited failure notes](docs/parity/INTEGRATION_NOTES.md#engine-and-ui-conflict-resolutions).
Classify any other failure against both parents. Check the ZIP against the layout and
URL rules below.

The parity fork also runs a public-workbook regression check using the release CLI in a
separate harness that is not part of this repository. Require zero guard regressions
and explain every file that worsens. At the code base of this hand-off (`0dd78a7a`), the
public run covered **40,702 files**, with **40,047 clean**, **479 failed to open**,
**2,742 gating calculation mismatches across 135 files**, and **41 round-trip differences**.
Each figure was unchanged from the previous parity baseline; this is a regression result,
not a claim of complete parity.

## Building from this source

The workspace declares Rust **1.95** as its minimum in [`Cargo.toml`](Cargo.toml).
There is no `rust-toolchain` or `rust-toolchain.toml` pin; [`.cargo/config.toml`](.cargo/config.toml)
defines the `xtask` alias, not a toolchain or default target. For native release binaries:

```sh
cargo build --release -p gridcraft-cli -p gridcraft
```

The outputs are `target/release/gridcraft-cli` and `target/release/gridcraft` by default
(with `.exe` on Windows). See the [CLI guide](docs/cli.md) and [upstream README](README.md)
for usage. `CRAFT_FONTS_DIR` is an optional build input for bundled fonts; see
[release inputs](docs/releasing.md) and the [package environment](packaging/env.sh).

Compared with upstream v0.20.0, the workspace adds the `gridcraft-fontmetrics` crate
(`crates/fontmetrics`). `gridcraft-cli` now depends on `gridcraft-ui-egui` and `gridcraft-xlsx`,
so a CLI build also compiles the UI crate. The fork's own ODS reader replaces `craft-ods`, which
is no longer used; `flate2` and `crc32fast` are direct dependencies of the XLSX crate. To read
the Region setting, the desktop app adds `objc2-foundation` on macOS and winsafe's `advapi`
feature on Windows. `Cargo.lock` gains no third-party package.

For the web app, put Trunk on `PATH`. This hand-off uses Rust **1.100.0**
and Trunk **0.22.2**. Like upstream's published v0.20.0 web release, it does not bundle
craft-fonts. For native release builds that bundle fonts, use [storytold/craft-fonts](https://github.com/storytold/craft-fonts)
at `b076417b5880bd4154bd22f00695b1d28c6bea83`, the same ref as upstream's native release workflow.

The fork adds `packaging/web/package.sh --reproducible` and `cargo xtask web-zip`.
The flag rebuilds with the locked Cargo dependencies, builds in `target/` under the checkout
(ignoring `CARGO_TARGET_DIR`), remaps the checkout, home, Cargo and rustup paths, and pins
Trunk's `wasm-opt` to `version_131`, the default for Trunk 0.22.2. Trunk can still use a binary
on `PATH` if it reports the pinned version; otherwise it resolves the pinned release. When
upgrading Trunk, check the new version's default `wasm-opt` and update the pin in
`packaging/web/package.sh` together with the Trunk version. Reproducible mode clears inherited
`TRUNK_*`, `CARGO_PROFILE_*`, `CARGO_BUILD_*` (except `CARGO_BUILD_JOBS`),
`CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_*`, `CARGO_INCREMENTAL`, `WASM_BINDGEN_*` and
`BINARYEN_*` before setting its own wasm-opt pin, target directory and Rust flags. The
`web-zip <site-directory> <out.zip>` command writes sorted
entries, fixed timestamps and permissions, and Deflate level 9 from the locked `zip` crate (its
`zlib-rs` backend). The default package command still calls the `zip` CLI. Neither Python nor the `zip`
CLI is needed to produce a reproducible ZIP.

For the same source and build inputs, the script does not control:

- The Rust toolchain (1.100.0 for this hand-off), including `RUSTC`, `RUSTUP_TOOLCHAIN` and
  compiler wrappers set through `RUSTC_WRAPPER` or `RUSTC_WORKSPACE_WRAPPER`.
- Cargo configuration outside the repo, such as `[profile.release]` in `$CARGO_HOME/config.toml`
  or a parent directory's `.cargo/config.toml`.
- The installed Trunk version (0.22.2 for this hand-off) and the binaries for the selected tool
  versions: wasm-opt `version_131` and wasm-bindgen from Cargo's locked dependencies unless a
  `[tools]` entry in `Trunk.toml` overrides it. This repository has no such entry.

The publishing workflow pins Rust and Trunk; the local package script does not. Matching hashes
have been checked across checkout paths on macOS arm64, not across operating systems. Verify the
checksum of the artifact you actually download rather than reusing the macOS hand-off checksum.

From the repository root:

```bash
rustup target add wasm32-unknown-unknown
env -u CRAFT_FONTS_DIR -u CRAFT_FONTS_REQUIRED -u GRIDCRAFT_VERSION -u DIST \
  packaging/web/package.sh --reproducible
shasum -a 256 dist/release/gridcraft-web-0.20.0.zip
```

The script builds the static site in `dist/web/` and writes
`dist/release/gridcraft-web-0.20.0.zip` by default. Set `DIST` to put the ZIP elsewhere.
Keep the default version when building this hand-off. For GeoSuite's fetch script, check the
actual ZIP, not just the staging tree:

- Exactly one top-level directory, `gridcraft-web-<version>/`, with `index.html`,
  `HOSTING.md`, `LICENSE-MIT`, `LICENSE-APACHE` and `NOTICE` immediately inside it.
- All entries are regular files or directories, not symlinks or other special entries.
- No root-absolute URLs in `index.html`; asset URLs resolve under the editor's hosting
  path, not the domain root.

Check the finished ZIP with Python 3, without depending on how `zipinfo` prints modes:

```bash
python3 - <<'PY'
import os
import re
import stat
from pathlib import Path
from zipfile import ZipFile

archive = 'dist/release/gridcraft-web-0.20.0.zip'
root = 'gridcraft-web-0.20.0/'
required = {'index.html', 'HOSTING.md', 'LICENSE-MIT', 'LICENSE-APACHE', 'NOTICE'}
# Check concrete build-host paths, not a bare username or the generic URL fragment /home/.
home = Path.home()
build_dirs = (home, Path.cwd(), Path(os.environ.get('CARGO_HOME') or home / '.cargo'),
              Path(os.environ.get('RUSTUP_HOME') or home / '.rustup'))
private = {b'/Users/', b'C:\\Users\\'} | {os.fsencode(path.resolve()) + os.fsencode(os.sep)
                                          for path in build_dirs if path.resolve().parent != path.resolve()}
with ZipFile(archive) as package:
    entries = {entry.filename: entry for entry in package.infolist()}
    assert len(entries) == len(package.infolist()), 'duplicate ZIP entry'
    assert root in entries and entries[root].is_dir(), 'missing ZIP root'
    assert package.testzip() is None, 'CRC check failed'
    for name, entry in entries.items():
        assert name.startswith(root), f'outside ZIP root: {name}'
        assert not {'', '.', '..'}.intersection(name.rstrip('/').split('/')) and '\\' not in name, name
        kind = stat.S_IFDIR if entry.is_dir() else stat.S_IFREG
        assert stat.S_IFMT(entry.external_attr >> 16) == kind, f'special ZIP entry: {name}'
        contents = package.read(entry)
        assert not any(token in contents or token in os.fsencode(name) for token in private), name
    for name in required:
        assert root + name in entries and not entries[root + name].is_dir(), name
    index = package.read(root + 'index.html')
    # Attribute values, JS strings (including `module_or_path: '/…'`) and CSS `url(/…)`.
    root_absolute = rb'''(?:[=:(,]|\bfrom|\bimport)\s*["'`]/(?!/)|\burl\(\s*/(?!/)'''
    assert not re.search(root_absolute, index), 'root-absolute URL'
print('ZIP layout, CRCs, URLs and local-path checks passed')
PY
```

See [`packaging/web/package.sh`](packaging/web/package.sh), the
[Trunk configuration](apps/gridcraft-web/Trunk.toml) and the
[hosting and embed guide](packaging/web/README.md), shipped in the ZIP as `HOSTING.md`.

## Automated web releases

[The web release workflow](.github/workflows/publish-web-release.yml) runs on every push to
`integrated` and can also be dispatched manually on that branch. It checks out the triggering
commit on Ubuntu 24.04 x64 and runs `packaging/web/package.sh --reproducible` without bundled
craft-fonts. A newer push cancels an older run; only the current branch tip is eligible to publish.

The fork must use `integrated` as its default branch. GitHub requires the workflow file to be
on the default branch for manual dispatch, and its built-in `GITHUB_TOKEN` cannot create a release
for a commit that changes workflow files relative to the default branch.

The release is tagged `web-<first 12 lowercase hex characters of the commit>` and has two
uploaded assets: the package script's `gridcraft-web-<workspace-version>.zip` and its
`gridcraft-web-<workspace-version>.zip.sha256`. The latter is one `sha256sum` line: 64 lowercase
hex characters, two spaces, the ZIP basename and a newline. The release body records the full
commit SHA, branch, toolchain and tool versions, build command and ZIP SHA-256. The workspace
version and asset filename can repeat across commits; use the release tag or full SHA as identity.

Both assets are uploaded to a draft before it becomes a published, non-prerelease GitHub
release marked latest. The body also names the runner image version, because the `ubuntu-24.04`
label moves to newer images. After publishing, the workflow briefly retries verification that
the tag points to the commit and the release is latest. It accepts a different latest release
only when that release belongs to a newer branch tip (`web-<first 12 hex of the tip>`).
A rerun leaves an already-published release untouched; if verification failed after publication,
inspect the tag and latest status on GitHub rather than expecting a rerun to repair them.
An interrupted draft for the same commit can be completed on retry. A commit that was
superseded mid-run can be left as a draft, which only users with push access see.

Rerunning an older run can cancel the current tip's in-progress run. The older run does not
publish when it sees a newer tip. If the tip has no published release, dispatch the workflow
on `integrated` (or rerun the tip's own run).

To pick up a build, query the fork's GitHub Releases API and select a published `web-*` release
(`GET /repos/neilcawse/gridcraft/releases/latest` when the latest release is a web release).
Download the matching ZIP and checksum asset from that release into the same directory and run
`sha256sum -c <zip>.sha256` there before vendoring. The ZIP keeps its single
`gridcraft-web-<workspace-version>/` root; use its actual member count for the consumer pin.

## Licence and attribution

Upstream's dual [MIT](LICENSE-MIT) / [Apache-2.0](LICENSE-APACHE) licensing applies to the
code. The fork's [NOTICE](NOTICE) adds the SIL Open Font License 1.1 terms for the numeric
advance-width tables in `crates/fontmetrics` (from Liberation Fonts 2.1.5 and Carlito 1.104;
no font files), and [ATTRIBUTION.md](ATTRIBUTION.md) records their sources. Keep `NOTICE` and
`ATTRIBUTION.md` with redistributions.
