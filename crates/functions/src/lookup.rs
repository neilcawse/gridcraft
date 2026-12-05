//! Lookup and reference functions over evaluated arrays: VLOOKUP, HLOOKUP, LOOKUP, MATCH,
//! XLOOKUP, XMATCH, INDEX, ROWS, COLUMNS, TRANSPOSE, ADDRESS.
//!
//! Reference-only behaviour (INDEX returning a reference, OFFSET, ROW…) belongs to the host.

use std::cmp::Ordering;

use gridcraft_core::parse::parse_number_text;
use gridcraft_core::{Array, CellError, Value, col_to_letters, compare};

use crate::criteria::{CompiledWildcard, has_wildcards, lookup_equal};
use crate::util::{R, arg, array_val, as_array, has, int, num, opt_bool, opt_int, opt_num, text, text_val};
use crate::{Arg, Ctx, FnSpec};

// ---------------------------------------------------------------------------------------------
// Search helpers

/// Lookup needle: the scalar to look for. Blank looks for 0; errors propagate.
fn needle(args: &[Arg], i: usize) -> R<Value> {
    match arg(args, i)?.value.scalar() {
        Value::Error(e) => Err(e),
        Value::Empty => Ok(Value::Number(0.0)),
        v => Ok(v),
    }
}

/// Order of two values for the approximate and binary searches: [`compare`], except that numbers
/// compare exactly. Excel's `=` treats numbers equal to 15 significant digits as equal, but its
/// lookups don't. Observed in Excel 365 with A1 holding
/// `=0.1+0.2` (0.30000000000000004): `A1=0.3` is TRUE, yet `MATCH(0.3,A1,1)` is #N/A because
/// A1 is larger, and in {0.1;0.2;0.3;A1;0.4} `MATCH(0.3,…,1)` is 3 and `MATCH(A1,…,1)` is 4.
/// The same holds for `=100+1E-14` against 100, and in every XLOOKUP / XMATCH mode.
fn lookup_order(a: &Value, b: &Value) -> Ordering {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.partial_cmp(y).unwrap_or_else(|| compare(a, b)),
        _ => compare(a, b),
    }
}

fn same_type(a: &Value, b: &Value) -> bool {
    matches!((a, b), (Value::Number(_), Value::Number(_)) | (Value::Text(_), Value::Text(_)) | (Value::Bool(_), Value::Bool(_)))
}

/// Exact search (first match, or last when `reverse`). Text needles match wildcards when `wild`.
fn find_exact(x: &Value, hay: &[Value], wild: bool, reverse: bool) -> Option<usize> {
    if wild
        && let Value::Text(pat) = x
        && has_wildcards(pat)
    {
        let compiled = CompiledWildcard::new(pat);
        return if reverse {
            hay.iter().rposition(|v| matches!(v, Value::Text(t) if compiled.matches(t)))
        } else {
            hay.iter().position(|v| matches!(v, Value::Text(t) if compiled.matches(t)))
        };
    }
    if reverse { hay.iter().rposition(|v| lookup_equal(x, v, false)) } else { hay.iter().position(|v| lookup_equal(x, v, false)) }
}

/// Exact search in an [`Array`]: uses [`Array::text_positions`] or [`Array::number_positions`]
/// when available, falling back to [`find_exact`].
fn find_exact_in_array(x: &Value, arr: &Array, wild: bool, reverse: bool) -> Option<usize> {
    match x {
        Value::Text(t) if !(wild && has_wildcards(t)) => {
            if let Some(pos) = arr.text_positions(t) {
                return if reverse { pos.last().map(|&i| i as usize) } else { pos.first().map(|&i| i as usize) };
            }
        }
        Value::Number(n) => {
            if let Some(pos) = arr.number_positions(*n) {
                return if reverse { pos.last().map(|&i| i as usize) } else { pos.first().map(|&i| i as usize) };
            }
        }
        _ => {}
    }
    find_exact(x, &arr.data, wild, reverse)
}

/// Legacy approximate lookup in ascending data, or descending for `MATCH(...,-1)`. Excel's
/// documentation requires sorted input and does not specify the result of unsorted lookups.
/// Our search skips other types: prefer the first compatible key at or after the midpoint, then
/// fall back to a compatible key before it. On equality, use the end of the contiguous run of
/// equal keys.
fn bsearch_last(x: &Value, hay: &[Value], desc: bool) -> Option<usize> {
    bsearch_last_within(x, hay, desc, hay.len())
}

/// Approximate search over `len` entries, with blanks beyond the materialized `hay`.
/// A whole linked column's midpoint may be past the saved cells, so a probe falls back
/// to the last compatible saved entry without scanning the implicit blank tail.
fn bsearch_last_within(x: &Value, hay: &[Value], desc: bool, len: usize) -> Option<usize> {
    let last = hay.len().checked_sub(1)?;
    let mut hi = len.max(hay.len()) - 1;
    let mut lo = 0usize;
    let mut best = None;
    let typed = |j: &usize| hay.get(*j).is_some_and(|v| same_type(x, v));
    while lo <= hi {
        let mid = lo + (hi - lo) / 2;
        let (j, above) = match (mid..=hi.min(last)).find(typed) {
            Some(j) => (j, true),
            None => match (lo..mid.min(hay.len())).rev().find(typed) {
                Some(j) => (j, false),
                None => break,
            },
        };
        let v = hay.get(j)?;
        let o = lookup_order(v, x);
        if o == Ordering::Equal {
            let mut k = j;
            while hay.get(k + 1).is_some_and(|w| same_type(x, w) && lookup_order(w, x) == Ordering::Equal) {
                k += 1;
            }
            return Some(k);
        }
        let before = if desc { o == Ordering::Greater } else { o == Ordering::Less };
        if before {
            best = Some(j);
            if !above {
                // Everything from `mid` up is of other types.
                break;
            }
            lo = j + 1;
        } else {
            // Keep bisecting below the midpoint. This reproduces a saved Excel result from
            // row 8 of a whole linked column with 77 saved rows; narrowing below the fallback
            // probe reaches row 3 instead. The general probe order is inferred, not measured.
            let Some(h) = mid.checked_sub(1) else { break };
            hi = h;
        }
    }
    best
}

/// Order of an entry relative to the needle for XLOOKUP / XMATCH binary search (search mode ±2):
/// Excel's sort order over all types (numbers < text < logicals < errors), reversed for
/// descending data, with blanks always last like a sort leaves them; a blank needle is a blank
/// (see [`xneedle`]). Unlike the legacy approximate match no entry is skipped (observed:
/// `XLOOKUP(46523, {9700;"xyz";"xyz";160726; 204100;510300}, …, 0, 1, 2)` returns the row of the
/// first "xyz").
fn binary_order(v: &Value, x: &Value, desc: bool) -> Ordering {
    match (v, x) {
        (Value::Empty, Value::Empty) => Ordering::Equal,
        (Value::Empty, _) => Ordering::Greater,
        (_, Value::Empty) => Ordering::Less,
        _ if desc => lookup_order(v, x).reverse(),
        _ => lookup_order(v, x),
    }
}

/// Binary search for XLOOKUP / XMATCH (search mode 2, or -2 for descending data): the position of
/// the needle (`Equal`), else of the entry just below it (`Less`, next smaller) or just above it
/// (`Greater`, next larger). For approximate modes, descending data is searched as if reversed:
/// Excel's cached results in a public test workbook over 1,2,3,4,5,5,5,6,7,7,7,8,9 give the
/// first equal key ascending and the last descending. The next smaller of 7.1 is the last 7
/// ascending and the first descending. Exact-only descending duplicates were not measured.
fn bsearch_x(x: &Value, hay: &[Value], desc: bool, want: Ordering) -> Option<usize> {
    if desc && want == Ordering::Equal {
        let p = hay.partition_point(|v| binary_order(v, x, true) == Ordering::Less);
        return hay.get(p).is_some_and(|v| binary_order(v, x, true) == Ordering::Equal).then_some(p);
    }
    if desc {
        // Entries up to `end` are at or above the needle; the last of them is the match.
        let end = hay.partition_point(|v| binary_order(v, x, true) != Ordering::Greater);
        let at = end.checked_sub(1);
        let found = at.and_then(|i| hay.get(i)).is_some_and(|v| binary_order(v, x, true) == Ordering::Equal);
        match want {
            _ if found => at,
            Ordering::Equal => None,
            Ordering::Greater => at,
            Ordering::Less => (end < hay.len()).then_some(end),
        }
    } else {
        let p = hay.partition_point(|v| binary_order(v, x, false) == Ordering::Less);
        let found = hay.get(p).is_some_and(|v| binary_order(v, x, false) == Ordering::Equal);
        match want {
            _ if found => Some(p),
            Ordering::Equal => None,
            Ordering::Greater => (p < hay.len()).then_some(p),
            Ordering::Less => p.checked_sub(1),
        }
    }
}

/// A 1-D view of an array (row or column), `None` when it is 2-D.
fn vector(a: &Array) -> Option<&[Value]> {
    if a.rows == 1 || a.cols == 1 { Some(&a.data) } else { None }
}

fn column(a: &Array, c: usize) -> Vec<Value> {
    (0..a.rows).map(|r| a.get(r, c).cloned().unwrap_or(Value::Empty)).collect()
}

fn row(a: &Array, r: usize) -> Vec<Value> {
    (0..a.cols).map(|c| a.get(r, c).cloned().unwrap_or(Value::Empty)).collect()
}

// ---------------------------------------------------------------------------------------------
// VLOOKUP / HLOOKUP / LOOKUP / MATCH

/// Resolves the 0-based `(row_or_col_pos, col_or_row_index)` of a `VLOOKUP` or `HLOOKUP` against a
/// 1-D key array, without requiring the caller to materialize the rest of `table_array`.
/// The index and `range_lookup` arguments include whether each was read from a cell.
/// `linked_len` is the linked key vector's written length; a linked sheet with a failed,
/// empty cache provides no `keys_val`.
pub fn vh_lookup_pos(
    needle_val: &Value,
    keys_val: Option<&Value>,
    idx: (&Value, bool),
    approx: Option<(&Value, bool)>,
    max_len: usize,
    linked_len: Option<usize>,
) -> R<(usize, usize)> {
    let x = match needle_val.scalar() {
        Value::Error(e) => return Err(e),
        Value::Empty => Value::Number(0.0),
        v => v,
    };
    let (approx, linked_idx) = if linked_len.is_some() {
        // A failed, empty linked table reports no match when the index is #REF! and
        // the search mode is valid. Other errors keep the linked lookup's precedence:
        // the index and search mode are resolved before the search, with the same
        // argument coercion as any other table.
        if keys_val.is_none()
            && matches!(idx.0, Value::Error(CellError::Ref))
            && approx.is_none_or(|(v, from_ref)| range_lookup_arg(v, from_ref).is_ok())
        {
            return Err(CellError::NA);
        }
        let index = lookup_index_number(idx.0, idx.1, true)?;
        let approx = approx.map_or(Ok(true), |(v, from_ref)| range_lookup_arg(v, from_ref))?;
        if index >= max_len {
            return Err(CellError::Ref);
        }
        (approx, Some(index))
    } else {
        (local_lookup_mode(idx, approx)?, None)
    };
    let keys = as_array(keys_val.ok_or(CellError::NA)?);
    let pos = if approx {
        bsearch_last_within(&x, &keys.data, false, linked_len.unwrap_or(keys.data.len()))
    } else {
        find_exact_in_array(&x, &keys, true, false)
    };
    let pos = pos.ok_or(CellError::NA)?;
    Ok((
        pos,
        match linked_idx {
            Some(index) => index,
            None => lookup_index(idx.0, idx.1, max_len)?,
        },
    ))
}

/// The `range_lookup` of VLOOKUP / HLOOKUP. Text read from a cell is `#VALUE!`, even "TRUE"
/// (Excel 16: a cell holding the text "false" or "TRUE" there gives #VALUE!); a blank is FALSE.
fn range_lookup_arg(v: &Value, from_ref: bool) -> R<bool> {
    match v.scalar() {
        Value::Text(_) if from_ref => Err(CellError::Value),
        v => v.to_bool(),
    }
}

/// The 0-based column (VLOOKUP) or row (HLOOKUP) in a local table of width or height `len`.
/// Resolve a cell-read index and check the bounds only after a hit. An error read from a cell
/// returns `#REF!`. A numeric or numeric-text index is truncated; a result below 1 returns
/// `#VALUE!`, and one past the table returns `#REF!`.
fn lookup_index(v: &Value, from_ref: bool, len: usize) -> R<usize> {
    let idx = lookup_index_number(v, from_ref, false)?;
    if idx >= len { Err(CellError::Ref) } else { Ok(idx) }
}

/// Batch 5 (Excel for Mac 16.115.2): an index expression's error wins over invalid mode text
/// and a missed key. An error read from a cell is not an expression error. An error-valued
/// mode paired with an error-valued index was not measured, so retain mode-error precedence.
fn local_lookup_mode(idx: (&Value, bool), mode: Option<(&Value, bool)>) -> R<bool> {
    let (index, from_ref) = idx;
    if !from_ref && let Some(error) = scalar_error(index) {
        return Err(mode.and_then(|(v, _)| scalar_error(v)).unwrap_or(error));
    }
    mode.map_or(Ok(true), |(v, from_ref)| range_lookup_arg(v, from_ref))
}

fn scalar_error(v: &Value) -> Option<CellError> {
    match v {
        Value::Array(a) => a.data.first().and_then(Value::as_error),
        v => v.as_error(),
    }
}

/// [`lookup_index`] without the table bound.
fn lookup_index_number(v: &Value, from_ref: bool, linked: bool) -> R<usize> {
    let idx = match v.scalar() {
        Value::Error(_) if from_ref => return Err(CellError::Ref),
        Value::Error(e) => return Err(e),
        Value::Text(t) if from_ref => {
            // Linked tables retain their existing whole-number requirement for cell text.
            parse_number_text(&t).filter(|n| !linked || n.fract() == 0.0).ok_or(CellError::Ref)?
        }
        v => v.to_number()?,
    }
    .trunc();
    // NaN too: it would pass `idx < 1.0` and become index 0 (#2163).
    if idx.is_nan() || idx < 1.0 {
        return Err(CellError::Value);
    }
    Ok((idx as usize).saturating_sub(1))
}

/// Resolves the 0-based match position of `LOOKUP` against a 1-D key array; `len` as for
/// [`vh_lookup_pos`].
pub fn lookup_vec_pos(needle_val: &Value, keys_val: &Value, len: usize) -> R<usize> {
    let x = match needle_val.scalar() {
        Value::Error(e) => return Err(e),
        Value::Empty => Value::Number(0.0),
        v => v,
    };
    let keys = as_array(keys_val);
    bsearch_last_within(&x, &keys.data, false, len).ok_or(CellError::NA)
}

/// `VLOOKUP` (`vertical = true`) and `HLOOKUP` (`vertical = false`) over an evaluated table array.
fn vh_lookup(args: &[Arg], vertical: bool) -> R<Value> {
    let x = needle(args, 0)?;
    let table_arg = arg(args, 1)?;
    match &table_arg.value {
        Value::Error(e) => return Err(*e),
        // Text where the table should be is no table (Excel 365: `HLOOKUP(x,"Nothing",1)` is
        // #VALUE!, while a number or logical there is a one-cell table: `HLOOKUP(x,3,1)` is #N/A).
        Value::Text(_) if !table_arg.from_ref => return Err(CellError::Value),
        _ => {}
    }
    let mode = args.get(3).map(|a| (&a.value, a.from_ref));
    let idx_arg = arg(args, 2)?;
    let approx = local_lookup_mode((&idx_arg.value, idx_arg.from_ref), mode)?;
    let table = as_array(&table_arg.value);
    let len = if vertical { table.cols } else { table.rows };
    // An exact text or numeric key is found through the table's index without copying its first
    // column or row: the first indexed position in it, as positions ascend in row-major order.
    let first_in_key_axis = |pos: &[u32]| {
        if vertical {
            pos.iter().find(|&&p| (p as usize).is_multiple_of(table.cols)).map(|&p| p as usize / table.cols)
        } else {
            pos.iter().find(|&&p| (p as usize) < table.cols).map(|&p| p as usize)
        }
    };
    let indexed = if !approx && table.cols != 0 {
        match &x {
            Value::Text(t) if !has_wildcards(t) => table.text_positions(t).map(first_in_key_axis),
            Value::Number(n) => table.number_positions(*n).map(first_in_key_axis),
            _ => None,
        }
    } else {
        None
    };
    let pos = match indexed {
        Some(pos) => pos,
        None if !approx => {
            if let Value::Text(pat) = &x
                && has_wildcards(pat)
            {
                let compiled = CompiledWildcard::new(pat);
                if vertical {
                    (0..table.rows).find(|&r| matches!(table.get(r, 0), Some(Value::Text(t)) if compiled.matches(t)))
                } else {
                    (0..table.cols).find(|&c| matches!(table.get(0, c), Some(Value::Text(t)) if compiled.matches(t)))
                }
            } else if vertical {
                (0..table.rows).find(|&r| table.get(r, 0).is_some_and(|v| lookup_equal(&x, v, false)))
            } else {
                (0..table.cols).find(|&c| table.get(0, c).is_some_and(|v| lookup_equal(&x, v, false)))
            }
        }
        None => {
            let keys = if vertical { column(&table, 0) } else { row(&table, 0) };
            bsearch_last(&x, &keys, false)
        }
    };
    let pos = pos.ok_or(CellError::NA)?;
    let idx = lookup_index(&idx_arg.value, idx_arg.from_ref, len)?;
    let v = if vertical { table.get(pos, idx) } else { table.get(idx, pos) };
    // An empty target stays blank, as in Excel: ISBLANK sees it as blank and `&` /
    // CONCATENATE treat it as ""; only a formula's final result displays 0 (#374).
    Ok(v.cloned().unwrap_or(Value::Empty))
}

fn vlookup(a: &[Arg], _c: &mut dyn Ctx) -> R<Value> {
    vh_lookup(a, true)
}

fn hlookup(a: &[Arg], _c: &mut dyn Ctx) -> R<Value> {
    vh_lookup(a, false)
}

fn lookup(args: &[Arg], _c: &mut dyn Ctx) -> R<Value> {
    let x = needle(args, 0)?;
    let lv = &arg(args, 1)?.value;
    if let Value::Error(e) = lv {
        return Err(*e);
    }
    let la = as_array(lv);
    if args.len() >= 3 {
        let keys = if la.rows == 1 || la.cols == 1 { la.data.clone() } else { column(&la, 0) };
        let pos = bsearch_last(&x, &keys, false).ok_or(CellError::NA)?;
        let rv = &arg(args, 2)?.value;
        if let Value::Error(e) = rv {
            return Err(*e);
        }
        let ra = as_array(rv);
        let v = if ra.rows == 1 || ra.cols == 1 {
            ra.data.get(pos).cloned()
        } else if ra.rows >= keys.len() {
            ra.get(pos, 0).cloned()
        } else {
            None
        };
        return v.ok_or(CellError::NA);
    }
    // Array form: search the first row of a wide array, else the first column; return the
    // matching entry from the last row / column.
    if la.cols > la.rows {
        let keys = row(&la, 0);
        let pos = bsearch_last(&x, &keys, false).ok_or(CellError::NA)?;
        Ok(la.get(la.rows - 1, pos).cloned().unwrap_or(Value::Empty))
    } else {
        let keys = column(&la, 0);
        let pos = bsearch_last(&x, &keys, false).ok_or(CellError::NA)?;
        Ok(la.get(pos, la.cols - 1).cloned().unwrap_or(Value::Empty))
    }
}

fn match_fn(args: &[Arg], _c: &mut dyn Ctx) -> R<Value> {
    let x = needle(args, 0)?;
    let av = &arg(args, 1)?.value;
    if let Value::Error(e) = av {
        return Err(*e);
    }
    let arr = as_array(av);
    let hay = vector(&arr).ok_or(CellError::NA)?;
    let mt = opt_num(args, 2, 1.0)?;
    // Excel has been observed to match wildcard patterns in approximate modes too. Reuse exact
    // mode's pattern search; this does not establish parity for ties or misses.
    let wild = matches!(&x, Value::Text(t) if has_wildcards(t));
    let pos = if mt == 0.0 || wild {
        find_exact_in_array(&x, &arr, true, false)
    } else if mt > 0.0 {
        bsearch_last(&x, hay, false)
    } else {
        bsearch_last(&x, hay, true)
    };
    pos.map(|p| Value::Number((p + 1) as f64)).ok_or(CellError::NA)
}

// ---------------------------------------------------------------------------------------------
// XLOOKUP / XMATCH

/// XLOOKUP / XMATCH needle. Unlike the older lookups, a blank needle looks for a blank entry, not
/// 0: Excel's cached results in a public test workbook give the return value next to the first
/// blank key for `XLOOKUP(T12,R:R,S:S)` with T12 empty and for `XLOOKUP(,L:L,M:M,,1,2)`.
fn xneedle(args: &[Arg], i: usize) -> R<Value> {
    match arg(args, i)?.value.scalar() {
        Value::Error(e) => Err(e),
        v => Ok(v),
    }
}

/// Core XMATCH search: 0-based position in `hay`.
fn xsearch(x: &Value, arr: &Array, hay: &[Value], match_mode: i64, search_mode: i64) -> R<Option<usize>> {
    if !matches!(match_mode, -1..=3) || !matches!(search_mode, -2 | -1 | 1 | 2) {
        return Err(CellError::Value);
    }
    let reverse = search_mode == -1;
    if search_mode.abs() == 2 {
        // Pattern matches can't use a binary search: Excel's cached results in a public test
        // workbook give `#VALUE!` for wildcard mode 2 with search mode 2 or -2. Regex mode 3 is
        // taken to be the same (not measured).
        if match_mode >= 2 {
            return Err(CellError::Value);
        }
        // A blank needle only matches a blank entry; approximate binary probes must not fall through
        // to a numeric value (#4044).
        if matches!(x, Value::Empty) {
            return Ok(bsearch_x(x, hay, search_mode == -2, Ordering::Equal));
        }
        let want = match match_mode {
            0 => Ordering::Equal,
            -1 => Ordering::Less,
            _ => Ordering::Greater,
        };
        return Ok(bsearch_x(x, hay, search_mode == -2, want));
    }
    if match_mode == 3 {
        // Regex mode matches a pattern anywhere in an entry's text, case-sensitively like
        // REGEXTEST (Microsoft's announcement: "match against parts of text in a cell"). Only text
        // entries are tried, as for wildcards (`XMATCH(42,{"apple";"bannana"},3)` is #N/A).
        let re = crate::text::build_regex(&x.to_text()?, false)?;
        let hit = |v: &Value| matches!(v, Value::Text(t) if re.is_match(t));
        return Ok(if reverse { hay.iter().rposition(hit) } else { hay.iter().position(hit) });
    }
    if matches!(x, Value::Empty) {
        let blank = |v: &Value| matches!(v, Value::Empty);
        return Ok(if reverse { hay.iter().rposition(blank) } else { hay.iter().position(blank) });
    }
    if let Some(p) = find_exact_in_array(x, arr, match_mode == 2, reverse) {
        return Ok(Some(p));
    }
    if match_mode == 0 || match_mode == 2 {
        return Ok(None);
    }
    // Best candidate: the largest value below (mode -1) or smallest above (mode 1), across types
    // in Excel's sort order (numbers < text < logicals). Excel's cached results in a public test
    // workbook over keys {2;5;4;5;3;TRUE;"ala"}: the next smaller of FALSE is "ala", the next
    // larger of 10 is "ala" and the next larger of "qwerty" is TRUE. Blanks and errors are skipped.
    let order: Box<dyn Iterator<Item = usize>> = if reverse { Box::new((0..hay.len()).rev()) } else { Box::new(0..hay.len()) };
    let mut best: Option<usize> = None;
    for i in order {
        let Some(v) = hay.get(i) else { continue };
        if matches!(v, Value::Empty | Value::Error(_)) {
            continue;
        }
        let o = lookup_order(v, x);
        let candidate = if match_mode == -1 { o == Ordering::Less } else { o == Ordering::Greater };
        if !candidate {
            continue;
        }
        let better = match best.and_then(|b| hay.get(b)) {
            None => true,
            Some(bv) => {
                let c = lookup_order(v, bv);
                if match_mode == -1 { c == Ordering::Greater } else { c == Ordering::Less }
            }
        };
        if better {
            best = Some(i);
        }
    }
    Ok(best)
}

fn xlookup(args: &[Arg], _c: &mut dyn Ctx) -> R<Value> {
    let x = xneedle(args, 0)?;
    let lv = &arg(args, 1)?.value;
    if let Value::Error(e) = lv {
        return Err(*e);
    }
    let rv = &arg(args, 2)?.value;
    if let Value::Error(e) = rv {
        return Err(*e);
    }
    let la = as_array(lv);
    let ra = as_array(rv);
    let hay = vector(&la).ok_or(CellError::Value)?;
    // Orientation: a column lookup returns rows of the return array; a row lookup returns columns.
    let vertical = if la.rows == 1 && la.cols == 1 { ra.rows == 1 || ra.cols != 1 } else { la.cols == 1 };
    if vertical && ra.rows != la.rows || !vertical && ra.cols != la.cols {
        return Err(CellError::Value);
    }
    let mm = if has(args, 4) { opt_int(args, 4, 0)? } else { 0 };
    let sm = if has(args, 5) { opt_int(args, 5, 1)? } else { 1 };
    match xsearch(&x, &la, hay, mm, sm)? {
        Some(p) => {
            if vertical {
                let r = row(&ra, p);
                if r.len() == 1 {
                    return Ok(r.into_iter().next().unwrap_or(Value::Empty));
                }
                array_val(1, r.len(), r)
            } else {
                let c = column(&ra, p);
                if c.len() == 1 {
                    return Ok(c.into_iter().next().unwrap_or(Value::Empty));
                }
                array_val(c.len(), 1, c)
            }
        }
        None => {
            if has(args, 3) {
                Ok(arg(args, 3)?.value.clone())
            } else {
                Err(CellError::NA)
            }
        }
    }
}

fn xmatch(args: &[Arg], _c: &mut dyn Ctx) -> R<Value> {
    let x = xneedle(args, 0)?;
    let lv = &arg(args, 1)?.value;
    if let Value::Error(e) = lv {
        return Err(*e);
    }
    let arr = as_array(lv);
    let hay = vector(&arr).ok_or(CellError::Value)?;
    let mm = if has(args, 2) { int(args, 2)? } else { 0 };
    let sm = if has(args, 3) { int(args, 3)? } else { 1 };
    xsearch(&x, &arr, hay, mm, sm)?.map(|p| Value::Number((p + 1) as f64)).ok_or(CellError::NA)
}

// ---------------------------------------------------------------------------------------------
// INDEX / ROWS / COLUMNS / TRANSPOSE / ADDRESS

fn index(args: &[Arg], _c: &mut dyn Ctx) -> R<Value> {
    let av = &arg(args, 0)?.value;
    if let Value::Error(e) = av {
        return Err(*e);
    }
    let a = as_array(av);
    let r = if has(args, 1) { num(args, 1)? } else { 0.0 };
    let c = if has(args, 2) { num(args, 2)? } else { 0.0 };
    if has(args, 3) && num(args, 3)?.trunc() != 1.0 {
        return Err(CellError::Ref);
    }
    if r < 0.0 || c < 0.0 {
        return Err(CellError::Value);
    }
    let (mut r, mut c) = (r.trunc() as usize, c.trunc() as usize);
    // A single row with only one index: the index selects the column.
    if a.rows == 1 && args.len() == 2 && a.cols > 1 {
        c = r;
        r = 1;
    }
    if r > a.rows || c > a.cols {
        return Err(CellError::Ref);
    }
    match (r, c) {
        (0, 0) => Ok(Value::Array(std::sync::Arc::new(a.into_owned()))),
        (0, c) => {
            let v = column(&a, c - 1);
            if v.len() == 1 {
                return Ok(v.into_iter().next().unwrap_or(Value::Empty));
            }
            array_val(v.len(), 1, v)
        }
        (r, 0) => {
            let v = row(&a, r - 1);
            if v.len() == 1 {
                return Ok(v.into_iter().next().unwrap_or(Value::Empty));
            }
            array_val(1, v.len(), v)
        }
        (r, c) => a.get(r - 1, c - 1).cloned().ok_or(CellError::Ref),
    }
}

fn rows_fn(args: &[Arg], _c: &mut dyn Ctx) -> R<Value> {
    match &arg(args, 0)?.value {
        Value::Array(a) => Ok(Value::Number(a.rows as f64)),
        Value::Error(e) => Err(*e),
        _ => Ok(Value::Number(1.0)),
    }
}

fn columns_fn(args: &[Arg], _c: &mut dyn Ctx) -> R<Value> {
    match &arg(args, 0)?.value {
        Value::Array(a) => Ok(Value::Number(a.cols as f64)),
        Value::Error(e) => Err(*e),
        _ => Ok(Value::Number(1.0)),
    }
}

fn transpose(args: &[Arg], _c: &mut dyn Ctx) -> R<Value> {
    match &arg(args, 0)?.value {
        Value::Array(a) => Ok(Value::from(a.transpose())),
        v => Ok(v.clone()),
    }
}

/// Sheet text for ADDRESS, quoted when Excel quotes it. A `[Book]Sheet` prefix is judged by its
/// parts (Microsoft's ADDRESS examples: `"[Book1]Sheet1"` stays bare, `"EXCEL SHEET"` becomes
/// `'EXCEL SHEET'`). Unlike in a formula, `TRUE` and `FALSE` stay bare.
fn quote_sheet(s: &str) -> String {
    let bare = |p: &str| p.eq_ignore_ascii_case("TRUE") || p.eq_ignore_ascii_case("FALSE") || !gridcraft_core::sheet_needs_quotes(p);
    let word = |p: &str| !p.is_empty() && p.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '.');
    let plain = match s.strip_prefix('[').and_then(|r| r.split_once(']')) {
        Some((book, sheet)) => word(book) && bare(sheet),
        None => bare(s),
    };
    if plain { s.to_string() } else { format!("'{}'", s.replace('\'', "''")) }
}

fn address(args: &[Arg], _c: &mut dyn Ctx) -> R<Value> {
    let r = num(args, 0)?.trunc();
    let c = num(args, 1)?.trunc();
    let abs = if has(args, 2) { int(args, 2)? } else { 1 };
    let a1 = if has(args, 3) { opt_bool(args, 3, true)? } else { true };
    if !(1.0..=1_048_576.0).contains(&r) || !(1.0..=16_384.0).contains(&c) || !(1..=4).contains(&abs) {
        return Err(CellError::Value);
    }
    let (ri, ci) = (r as u32, c as u32);
    let (row_abs, col_abs) = match abs {
        1 => (true, true),
        2 => (true, false),
        3 => (false, true),
        _ => (false, false),
    };
    let cell = if a1 {
        format!("{}{}{}{}", if col_abs { "$" } else { "" }, col_to_letters(ci - 1), if row_abs { "$" } else { "" }, ri)
    } else {
        let rp = if row_abs { format!("R{ri}") } else { format!("R[{ri}]") };
        let cp = if col_abs { format!("C{ci}") } else { format!("C[{ci}]") };
        format!("{rp}{cp}")
    };
    if has(args, 4) {
        let sheet = text(args, 4)?;
        if sheet.is_empty() {
            return text_val(format!("!{cell}"));
        }
        return text_val(format!("{}!{cell}", quote_sheet(&sheet)));
    }
    text_val(cell)
}

fn getpivotdata(args: &[Arg], _c: &mut dyn Ctx) -> R<Value> {
    if args.len() < 2 || !args.len().is_multiple_of(2) {
        return Err(CellError::Value);
    }
    for a in args {
        if let Value::Error(e) = a.value.scalar() {
            return Err(e);
        }
    }
    Err(CellError::Ref)
}

const XL: &[bool] = &[true, false, false, false, false, false];
const VL: &[bool] = &[true, false, true, true];
const ML: &[bool] = &[true, false, true, true];
const IDX: &[bool] = &[false, true, true, true];

pub(crate) fn specs() -> Vec<FnSpec> {
    use crate::util::{A, S};
    vec![
        f!(
            "VLOOKUP",
            3,
            4,
            Lookup,
            VL,
            "VLOOKUP(lookup_value, table_array, col_index_num, [range_lookup])",
            "Finds a value in the first column of a table and returns the value in the same row of another column.",
            vlookup
        ),
        f!(
            "HLOOKUP",
            3,
            4,
            Lookup,
            VL,
            "HLOOKUP(lookup_value, table_array, row_index_num, [range_lookup])",
            "Finds a value in the first row of a table and returns the value in the same column of another row.",
            hlookup
        ),
        f!(
            "LOOKUP",
            2,
            3,
            Lookup,
            &[true, false, false],
            "LOOKUP(lookup_value, lookup_vector, [result_vector])",
            "Approximate lookup in a sorted vector or the first row/column of an array.",
            lookup
        ),
        f!(
            "MATCH",
            2,
            3,
            Lookup,
            &[true, false, true],
            "MATCH(lookup_value, lookup_array, [match_type])",
            "Returns the 1-based position of a value in a row or column.",
            match_fn
        ),
        f!(
            "XLOOKUP",
            3,
            6,
            Lookup,
            XL,
            "XLOOKUP(lookup_value, lookup_array, return_array, [if_not_found], [match_mode], [search_mode])",
            "Searches a row or column and returns the matching item, row or column from another array.",
            xlookup
        ),
        f!(
            "XMATCH",
            2,
            4,
            Lookup,
            ML,
            "XMATCH(lookup_value, lookup_array, [match_mode], [search_mode])",
            "Returns the position of a value in a row or column with flexible match and search modes.",
            xmatch
        ),
        f!(
            "INDEX",
            2,
            4,
            Lookup,
            IDX,
            "INDEX(array, row_num, [column_num], [area_num])",
            "Returns the element, row or column of an array at the given position.",
            index
        ),
        f!("ROWS", 1, 1, Lookup, A, "ROWS(array)", "Counts the rows in an array or range.", rows_fn),
        f!("COLUMNS", 1, 1, Lookup, A, "COLUMNS(array)", "Counts the columns in an array or range.", columns_fn),
        f!("TRANSPOSE", 1, 1, Lookup, A, "TRANSPOSE(array)", "Swaps the rows and columns of an array.", transpose),
        f!(
            "ADDRESS",
            2,
            5,
            Lookup,
            S,
            "ADDRESS(row_num, column_num, [abs_num], [a1], [sheet_text])",
            "Builds a cell address as text from row and column numbers.",
            address
        ),
        f!(
            "GETPIVOTDATA",
            2,
            254,
            Lookup,
            S,
            "GETPIVOTDATA(data_field, pivot_table, [field1, item1], ...)",
            "Returns data stored in a PivotTable report.",
            getpivotdata
        ),
    ]
}

#[cfg(test)]
mod tests {
    use gridcraft_core::{CellError, Value};

    use crate::Arg;
    use crate::util::testutil::*;

    fn table() -> Value {
        arr(vec![
            vec![nv(1.0), tv("one"), nv(10.0)],
            vec![nv(2.0), tv("two"), nv(20.0)],
            vec![nv(3.0), tv("three"), nv(30.0)],
            vec![nv(5.0), tv("five"), Value::Empty],
        ])
    }

    fn names() -> Value {
        arr(vec![vec![tv("Apple"), nv(1.0)], vec![tv("Banana"), nv(2.0)], vec![tv("Cherry"), nv(3.0)]])
    }

    #[test]
    fn vlookup() {
        is_text(ev("VLOOKUP", vec![n(2.0), rf(table()), n(2.0)]), "two");
        is_text(ev("VLOOKUP", vec![n(4.0), rf(table()), n(2.0)]), "three");
        is_text(ev("VLOOKUP", vec![n(4.0), rf(table()), n(2.0), b(true)]), "three");
        is_text(ev("VLOOKUP", vec![n(99.0), rf(table()), n(2.0)]), "five");
        is_err(ev("VLOOKUP", vec![n(0.5), rf(table()), n(2.0)]), CellError::NA);
        is_err(ev("VLOOKUP", vec![n(4.0), rf(table()), n(2.0), b(false)]), CellError::NA);
        is_err(ev("VLOOKUP", vec![n(4.0), rf(table()), n(2.0), empty()]), CellError::NA);
        close(ev("VLOOKUP", vec![n(3.0), rf(table()), n(3.0), b(false)]), 30.0);
        // An empty target stays blank (the cell displays 0 only as a final result) (#374).
        assert_eq!(ev("VLOOKUP", vec![n(5.0), rf(table()), n(3.0), b(false)]), Value::Empty);
        is_err(ev("VLOOKUP", vec![n(3.0), rf(table()), n(4.0)]), CellError::Ref);
        is_err(ev("VLOOKUP", vec![n(3.0), rf(table()), n(0.0)]), CellError::Value);
        close(ev("VLOOKUP", vec![t("b*"), rf(names()), n(2.0), b(false)]), 2.0);
        close(ev("VLOOKUP", vec![t("cherry"), rf(names()), n(2.0), b(false)]), 3.0);
        close(ev("VLOOKUP", vec![t("?pple"), rf(names()), n(2.0), b(false)]), 1.0);
        close(ev("VLOOKUP", vec![t("Bz"), rf(names()), n(2.0)]), 2.0);
        is_err(ev("VLOOKUP", vec![e(CellError::Div0), rf(names()), n(2.0)]), CellError::Div0);
        // A miss returns #N/A before validating a cell-read or numeric index. A computed error
        // instead wins before a miss, as in Excel's cache in Enron's larryoptmodel.xlsx.
        is_err(ev("VLOOKUP", vec![n(3.0), rf(table()), e(CellError::NA), b(false)]), CellError::NA);
        is_err(ev("VLOOKUP", vec![n(0.5), rf(table()), n(9.0), b(false)]), CellError::NA);
        is_err(ev("VLOOKUP", vec![n(0.5), rf(table()), n(0.0), b(false)]), CellError::NA);
        is_err(ev("HLOOKUP", vec![n(0.5), rf(table()), n(9.0), b(false)]), CellError::NA);
        is_err(ev("VLOOKUP", vec![n(0.5), rf(table()), e(CellError::Div0), b(false)]), CellError::Div0);
        is_err(ev("HLOOKUP", vec![n(0.5), rf(table()), e(CellError::Div0), b(false)]), CellError::Div0);
        is_err(ev("VLOOKUP", vec![n(0.5), rf(table()), rf(Value::Error(CellError::Div0)), b(false)]), CellError::NA);
        // Cell errors and nonnumeric cell text still fail reference-text coercion.
        for idx in [rf(Value::Error(CellError::Div0)), rf(Value::Error(CellError::NA)), rf(tv("abc"))] {
            is_err(ev("VLOOKUP", vec![n(3.0), rf(table()), idx, b(false)]), CellError::Ref);
        }
        for text in ["0.9", "-0.5"] {
            is_err(ev("VLOOKUP", vec![n(3.0), rf(table()), rf(tv(text)), b(false)]), CellError::Value);
        }
        for text in ["2", " 2 ", "29.9e-1"] {
            is_text(ev("VLOOKUP", vec![n(3.0), rf(table()), rf(tv(text)), b(false)]), "three");
        }
        close(ev("VLOOKUP", vec![n(3.0), rf(table()), rf(tv("1.0")), b(false)]), 3.0);
        close(ev("VLOOKUP", vec![n(3.0), rf(table()), rf(tv("3.9")), b(false)]), 30.0);
        is_err(ev("VLOOKUP", vec![n(3.0), rf(table()), rf(tv("4.1")), b(false)]), CellError::Ref);
        close(ev("VLOOKUP", vec![n(3.0), rf(table()), t("3"), b(false)]), 30.0);
        is_err(ev("VLOOKUP", vec![n(3.0), rf(table()), t("invalid"), b(false)]), CellError::Value);
        is_text(ev("VLOOKUP", vec![n(3.0), rf(table()), t("2.75"), b(false)]), "three");
        close(ev("VLOOKUP", vec![n(1.0), rf(table()), b(true), b(false)]), 1.0);
        is_err(ev("VLOOKUP", vec![n(3.0), rf(table()), b(false), b(false)]), CellError::Value);
        is_err(ev("VLOOKUP", vec![n(3.0), rf(table()), rf(Value::Empty), b(false)]), CellError::Value);
        // An error in the mode wins over text in the index; text in the mode cell is #VALUE!.
        is_err(ev("VLOOKUP", vec![n(3.0), rf(table()), rf(tv("x")), rf(Value::Error(CellError::NA))]), CellError::NA);
        is_err(ev("VLOOKUP", vec![n(3.0), rf(table()), n(2.0), rf(tv("TRUE"))]), CellError::Value);
        is_text(ev("VLOOKUP", vec![n(3.0), rf(table()), n(2.0), t("TRUE")]), "three");
        // A blank range_lookup is FALSE: an exact match.
        is_err(ev("VLOOKUP", vec![n(4.0), rf(table()), n(2.0), rf(Value::Empty)]), CellError::NA);
        // Lifting over the lookup value.
        let r = ev("VLOOKUP", vec![av(col(&[1.0, 3.0])), rf(table()), n(3.0), b(false)]);
        assert_eq!(rows_of(&r), vec![vec![nv(10.0)], vec![nv(30.0)]]);
        // Indexed exact lookups (tables >= 64 cells, queried more than once) match only column 0.
        let mut rows = Vec::new();
        for r in 0..40 {
            rows.push(vec![tv(&format!("k-{r}")), tv("k-35"), nv(r as f64)]);
        }
        let big = rf(arr(rows));
        for r in [0, 35, 39] {
            close(ev("VLOOKUP", vec![t(&format!("K-{r}")), big.clone(), n(3.0), b(false)]), r as f64);
        }
        let mut num_rows = Vec::new();
        for r in 0..40 {
            num_rows.push(vec![nv(r as f64), nv(35.0), tv(&format!("v-{r}"))]);
        }
        let big_num = rf(arr(num_rows));
        for r in [0, 35, 39] {
            is_text(ev("VLOOKUP", vec![n(r as f64), big_num.clone(), n(3.0), b(false)]), &format!("v-{r}"));
        }
        close(ev("VLOOKUP", vec![n(-0.0), big_num, n(2.0), b(false)]), 35.0);
    }

    #[test]
    fn hlookup() {
        let t2 = arr(vec![vec![nv(1.0), nv(2.0), nv(3.0)], vec![tv("a"), tv("b"), tv("c")]]);
        is_text(ev("HLOOKUP", vec![n(2.0), rf(t2.clone()), n(2.0), b(false)]), "b");
        is_text(ev("HLOOKUP", vec![n(2.5), rf(t2.clone()), n(2.0)]), "b");
        is_err(ev("HLOOKUP", vec![n(2.0), rf(t2), n(3.0)]), CellError::Ref);
    }

    #[test]
    fn lookup_fn() {
        close(ev("LOOKUP", vec![n(4.0), av(row(&[1.0, 3.0, 5.0])), av(row(&[10.0, 30.0, 50.0]))]), 30.0);
        close(ev("LOOKUP", vec![n(5.0), av(row(&[1.0, 3.0, 5.0])), av(col(&[10.0, 30.0, 50.0]))]), 50.0);
        is_err(ev("LOOKUP", vec![n(0.0), av(row(&[1.0, 3.0, 5.0]))]), CellError::NA);
        close(ev("LOOKUP", vec![n(2.5), rf(table())]), 20.0);
        let wide = arr(vec![vec![nv(1.0), nv(2.0), nv(3.0)], vec![tv("a"), tv("b"), tv("c")]]);
        is_text(ev("LOOKUP", vec![n(2.0), av(wide)]), "b");
        // Text mixed in is skipped.
        let mixed = arr(vec![vec![nv(1.0), tv("x"), nv(3.0), tv("y")]]);
        close(ev("LOOKUP", vec![n(9.0), av(mixed.clone()), av(row(&[1.0, 2.0, 3.0, 4.0]))]), 3.0);
        close(ev("LOOKUP", vec![t("zz"), av(mixed), av(row(&[1.0, 2.0, 3.0, 4.0]))]), 4.0);
    }

    /// Approximate matches over unsorted, mixed-type data as observed in Excel
    /// (FormulaEvalTestData rows "Vlookup", "Hlookup", "Lookup"): Excel bisects the whole
    /// vector and stops at an equal entry, so answers differ from a "best entry" scan.
    #[test]
    fn approximate_match_follows_bisection() {
        // B6:H12 of the test data: header row, then one row per data kind.
        let data = arr(vec![
            vec![tv("INTEGRAL"), tv("DOUBLE"), tv("BLANK"), tv("STRING"), tv("REF"), tv("AREA (rows)"), Value::Empty],
            vec![nv(0.0), nv(0.0), Value::Empty, tv(""), nv(0.0), nv(1.0), nv(2.0)],
            vec![nv(1.0), nv(0.00001), Value::Empty, tv("nospaces"), nv(1.0), nv(1.001), nv(2.999)],
            vec![nv(2.0), nv(1.1), Value::Empty, tv("sp ace s"), nv(9999999999.0), nv(2.3456), nv(3.4567)],
            vec![nv(534.0), nv(1.00001), Value::Empty, tv("endsWithSpace "), nv(0.00001), tv("alphanum"), nv(3.0)],
            vec![nv(9999999999.0), nv(2.99999), Value::Empty, tv(" beginsWithSpace"), nv(0.0), tv("blanksIncl"), Value::Empty],
            vec![nv(-9999999999.0), nv(999999.99999), Value::Empty, tv("non-numeric"), tv("sp ace s"), tv("E8"), nv(545.0)],
        ]);
        close(ev("VLOOKUP", vec![n(534.0), rf(data.clone()), n(2.0)]), 1.00001);
        is_text(ev("VLOOKUP", vec![n(534.0), rf(data.clone()), n(4.0)]), "endsWithSpace ");
        is_text(ev("VLOOKUP", vec![n(534.0), rf(data.clone()), n(4.0), b(true)]), "endsWithSpace ");
        is_text(ev("HLOOKUP", vec![t("STRING"), rf(data.clone()), n(6.0), b(true)]), " beginsWithSpace");
        let keys = arr(vec![vec![tv("DOUBLE"), tv("BLANK"), tv("STRING"), tv("REF"), tv("AREA (rows)")]]);
        let results = arr(vec![vec![nv(1.1), Value::Empty, tv("sp ace s"), nv(9999999999.0), nv(2.3456)]]);
        close(ev("LOOKUP", vec![t("DOUBLE"), rf(keys), rf(results)]), 1.1);
        let b6_b15 = col(&[0.0, 1.0, 2.0, 534.0, 9999999999.0, -9999999999.0, -534.0, -2.0, -1.0]);
        let mut keys = vec![tv("INTEGRAL")];
        keys.extend(rows_of(&b6_b15).into_iter().flatten());
        let words = ["STRING", "", "nospaces", "sp ace s", "endsWithSpace ", " beginsWithSpace", "non-numeric", "0", "0.000001", "1"];
        let e_col = arr(words.iter().map(|w| vec![tv(w)]).collect());
        is_text(ev("LOOKUP", vec![n(534.0), rf(arr(keys.into_iter().map(|k| vec![k]).collect())), rf(e_col)]), "endsWithSpace ");
        // Sorted duplicates give the last one; descending data with MATCH -1 too.
        close(ev("MATCH", vec![n(2.0), av(row(&[1.0, 2.0, 2.0, 2.0, 3.0])), n(1.0)]), 4.0);
        close(ev("MATCH", vec![n(20.0), av(row(&[40.0, 20.0, 20.0, 10.0])), n(-1.0)]), 3.0);
        // Only text and blanks: no number to find.
        is_err(ev("MATCH", vec![n(5.0), av(arr(vec![vec![tv("a"), Value::Empty, tv("b")]]))]), CellError::NA);
        // A long run of trailing blanks (whole-column lookups) still finds the last number.
        let mut tall = vec![vec![nv(1.0)], vec![nv(2.0)], vec![nv(3.0)]];
        tall.extend((0..10_000).map(|_| vec![Value::Empty]));
        close(ev("MATCH", vec![n(9.0), rf(arr(tall))]), 3.0);
        // A probe of another type gives way to the nearest entry of the needle's type above it.
        let mut keys = vec![vec![tv("Header"), tv("Result")]];
        keys.extend((1..=8).map(|p| vec![nv(p as f64), nv(50.0 + p as f64)]));
        keys.extend([vec![Value::Empty, Value::Empty], vec![Value::Empty, Value::Empty]]);
        keys.extend([vec![tv("Beta"), nv(60.0)], vec![tv("Gamma"), nv(3.0)]]);
        let keys = arr(keys);
        close(ev("VLOOKUP", vec![t("Beta"), rf(keys.clone()), n(2.0)]), 60.0);
        close(ev("VLOOKUP", vec![t("Gamma"), rf(keys.clone()), n(2.0)]), 3.0);
        close(ev("VLOOKUP", vec![n(5.0), rf(keys.clone()), n(2.0)]), 55.0);
        close(ev("VLOOKUP", vec![n(99.0), rf(keys), n(2.0)]), 58.0);
    }

    /// Excel-cached values in the public fuse corpus file 1803f231…:
    /// `VLOOKUP(key,'[1]Cognos Feb 14, 2014'!$A:$I,7)` over a whole linked column that saved 77
    /// rows (report headings, two zeros, then sorted account codes) finds the key's own row 8.
    /// Each midpoint in the blank tail narrows the search to below it.
    #[test]
    fn approximate_match_over_a_whole_linked_column_halves_through_the_blank_tail() {
        let mut keys = vec![tv("Printed on: Feb 24, 2014"), tv(" West Valley"), tv(" Financial Summary"), tv("Fiscal Year: 2014"), nv(0.0), nv(0.0)];
        let codes = ["100_300130", "100_301120", "100_301125", "100_304010", "100_304020", "100_304168", "100_304190", "100_305200", "100_309600"];
        keys.extend(codes.iter().map(|c| tv(c)));
        keys.extend((keys.len()..75).map(|i| tv(&format!("100_31{i:04}"))));
        keys.push(tv("891_304169"));
        keys.push(Value::Empty);
        let keys = Value::from(gridcraft_core::Array::new(keys.len(), 1, keys).unwrap());
        let found = super::vh_lookup_pos(&tv("100_301120"), Some(&keys), (&nv(7.0), false), None, 9, Some(1_048_576));
        assert_eq!(found, Ok((7, 6)));
    }

    #[test]
    fn match_fn() {
        let v = col(&[10.0, 20.0, 30.0, 40.0]);
        close(ev("MATCH", vec![n(30.0), rf(v.clone()), n(0.0)]), 3.0);
        close(ev("MATCH", vec![n(35.0), rf(v.clone())]), 3.0);
        close(ev("MATCH", vec![n(35.0), rf(v.clone()), n(1.0)]), 3.0);
        close(ev("MATCH", vec![n(100.0), rf(v.clone())]), 4.0);
        is_err(ev("MATCH", vec![n(5.0), rf(v.clone())]), CellError::NA);
        is_err(ev("MATCH", vec![n(35.0), rf(v), n(0.0)]), CellError::NA);
        let d = col(&[40.0, 30.0, 20.0, 10.0]);
        close(ev("MATCH", vec![n(25.0), rf(d.clone()), n(-1.0)]), 2.0);
        close(ev("MATCH", vec![n(40.0), rf(d.clone()), n(-1.0)]), 1.0);
        is_err(ev("MATCH", vec![n(50.0), rf(d), n(-1.0)]), CellError::NA);
        let s = arr(vec![vec![tv("apple"), tv("banana"), tv("cherry")]]);
        close(ev("MATCH", vec![t("B*"), av(s.clone()), n(0.0)]), 2.0);
        close(ev("MATCH", vec![t("CHERRY"), av(s.clone()), n(0.0)]), 3.0);
        close(ev("MATCH", vec![t("c"), av(s.clone())]), 2.0);
        is_err(ev("MATCH", vec![n(1.0), rf(table())]), CellError::NA);
        close(ev("MATCH", vec![b(true), av(arr(vec![vec![nv(1.0), Value::Bool(true)]])), n(0.0)]), 2.0);
        // Exercise the pattern search in both approximate modes as well as exact mode.
        let names = arr(["Alpha", "Delta", "Eta", "Kappa", "Mu", "Chi"].iter().map(|s| vec![tv(s)]).collect());
        for mt in [1.0, -1.0, 0.0] {
            close(ev("MATCH", vec![t("et*"), rf(names.clone()), n(mt)]), 3.0);
            close(ev("MATCH", vec![t("??ppa"), rf(names.clone()), n(mt)]), 4.0);
            close(ev("MATCH", vec![t("K*?ppa"), rf(names.clone()), n(mt)]), 4.0);
            close(ev("MATCH", vec![t("*Mu*"), rf(names.clone()), n(mt)]), 5.0);
            is_err(ev("MATCH", vec![t("Z*"), rf(names.clone()), n(mt)]), CellError::NA);
        }
        close(ev("MATCH", vec![t("Mu*"), rf(names)]), 5.0);
    }

    #[test]
    fn xlookup() {
        let keys = col(&[1.0, 2.0, 3.0, 5.0]);
        let vals = col(&[10.0, 20.0, 30.0, 50.0]);
        close(ev("XLOOKUP", vec![n(3.0), rf(keys.clone()), rf(vals.clone())]), 30.0);
        is_err(ev("XLOOKUP", vec![n(4.0), rf(keys.clone()), rf(vals.clone())]), CellError::NA);
        is_text(ev("XLOOKUP", vec![n(4.0), rf(keys.clone()), rf(vals.clone()), t("none")]), "none");
        close(ev("XLOOKUP", vec![n(4.0), rf(keys.clone()), rf(vals.clone()), empty(), n(-1.0)]), 30.0);
        close(ev("XLOOKUP", vec![n(4.0), rf(keys.clone()), rf(vals.clone()), empty(), n(1.0)]), 50.0);
        is_err(ev("XLOOKUP", vec![n(6.0), rf(keys.clone()), rf(vals.clone()), empty(), n(1.0)]), CellError::NA);
        close(ev("XLOOKUP", vec![n(4.0), rf(keys.clone()), rf(vals.clone()), empty(), n(-1.0), n(2.0)]), 30.0);
        close(ev("XLOOKUP", vec![n(4.0), rf(keys.clone()), rf(vals.clone()), empty(), n(1.0), n(2.0)]), 50.0);
        close(ev("XLOOKUP", vec![n(5.0), rf(keys.clone()), rf(vals.clone()), empty(), n(0.0), n(2.0)]), 50.0);
        let dup = col(&[1.0, 2.0, 1.0]);
        let dv = col(&[10.0, 20.0, 30.0]);
        close(ev("XLOOKUP", vec![n(1.0), rf(dup.clone()), rf(dv.clone())]), 10.0);
        close(ev("XLOOKUP", vec![n(1.0), rf(dup), rf(dv), empty(), n(0.0), n(-1.0)]), 30.0);
        // Descending binary search.
        let desc = col(&[50.0, 30.0, 20.0, 10.0]);
        close(ev("XLOOKUP", vec![n(25.0), rf(desc.clone()), rf(col(&[1.0, 2.0, 3.0, 4.0])), empty(), n(-1.0), n(-2.0)]), 3.0);
        close(ev("XLOOKUP", vec![n(25.0), rf(desc), rf(col(&[1.0, 2.0, 3.0, 4.0])), empty(), n(1.0), n(-2.0)]), 2.0);
        // Wildcards only in mode 2.
        let names_col = arr(vec![vec![tv("Apple")], vec![tv("Banana")]]);
        is_err(ev("XLOOKUP", vec![t("b*"), rf(names_col.clone()), rf(col(&[1.0, 2.0]))]), CellError::NA);
        close(ev("XLOOKUP", vec![t("b*"), rf(names_col), rf(col(&[1.0, 2.0])), empty(), n(2.0)]), 2.0);
        // Returning a whole row.
        let r = ev("XLOOKUP", vec![n(2.0), rf(col(&[1.0, 2.0, 3.0])), rf(table_rows3())]);
        assert_eq!(rows_of(&r), vec![vec![nv(2.0), tv("two"), nv(20.0)]]);
        // Horizontal lookup returning a column.
        let hk = row(&[1.0, 2.0]);
        let hv = arr(vec![vec![tv("a"), tv("b")], vec![tv("c"), tv("d")]]);
        assert_eq!(rows_of(&ev("XLOOKUP", vec![n(2.0), av(hk.clone()), av(hv)])), vec![vec![tv("b")], vec![tv("d")]]);
        is_err(ev("XLOOKUP", vec![n(2.0), av(hk), av(col(&[1.0, 2.0, 3.0]))]), CellError::Value);
        is_err(ev("XLOOKUP", vec![n(2.0), rf(keys.clone()), rf(vals.clone()), empty(), n(4.0)]), CellError::Value);
        is_err(ev("XLOOKUP", vec![n(2.0), rf(table()), rf(vals)]), CellError::Value);
    }

    /// XLOOKUP binary search (search mode ±2). Observed in Excel (xlookup.xlsx, Sheet2): next
    /// larger over ascending data with text mixed in (0.22) and over descending data (0.24); the
    /// bisection compares across types in sort order (numbers < text) instead of skipping text.
    /// The other modes follow from the same order.
    #[test]
    fn xlookup_binary_search_observed() {
        let rates = col(&[0.1, 0.22, 0.24, 0.32, 0.35, 0.37]);
        let incomes = arr(vec![vec![nv(9700.0)], vec![tv("xyz")], vec![tv("xyz")], vec![nv(160726.0)], vec![nv(204100.0)], vec![nv(510300.0)]]);
        close(ev("XLOOKUP", vec![n(46523.0), rf(incomes.clone()), rf(rates.clone()), n(0.0), n(1.0), n(2.0)]), 0.22);
        close(ev("XLOOKUP", vec![n(46523.0), rf(incomes), rf(rates), n(0.0), n(-1.0), n(2.0)]), 0.1);
        let desc_incomes = col(&[510300.0, 204100.0, 160726.0, 84200.0, 39475.0, 9700.0]);
        let desc_rates = col(&[0.37, 0.35, 0.32, 0.24, 0.22, 0.1]);
        close(ev("XLOOKUP", vec![n(46523.0), rf(desc_incomes.clone()), rf(desc_rates.clone()), n(0.0), n(1.0), n(-2.0)]), 0.24);
        close(ev("XLOOKUP", vec![n(46523.0), rf(desc_incomes.clone()), rf(desc_rates.clone()), n(0.0), n(-1.0), n(-2.0)]), 0.22);
        close(ev("XLOOKUP", vec![n(84200.0), rf(desc_incomes), rf(desc_rates), n(0.0), n(0.0), n(-2.0)]), 0.24);
    }

    fn table_rows3() -> Value {
        arr(vec![vec![nv(1.0), tv("one"), nv(10.0)], vec![nv(2.0), tv("two"), nv(20.0)], vec![nv(3.0), tv("three"), nv(30.0)]])
    }

    /// Excel's cached results in a public test workbook: binary search over repeated keys returns
    /// the first found key ascending and the last descending; the next smaller of 7.1 is the last
    /// 7 ascending and the first 7 descending.
    #[test]
    fn xlookup_binary_search_repeated_keys() {
        let asc = [1.0, 2.0, 3.0, 4.0, 5.0, 5.0, 5.0, 6.0, 7.0, 7.0, 7.0, 8.0, 9.0];
        let pos = |x: f64, keys: &[f64], mm: f64, sm: f64| ev("XMATCH", vec![n(x), rf(col(keys)), n(mm), n(sm)]);
        close(pos(5.0, &asc, -1.0, 2.0), 5.0);
        close(pos(7.0, &asc, -1.0, 2.0), 9.0);
        close(pos(7.1, &asc, -1.0, 2.0), 11.0);
        close(pos(4.8, &asc, 1.0, 2.0), 5.0);
        close(pos(5.0, &asc, 0.0, 2.0), 5.0);
        let desc: Vec<f64> = asc.iter().rev().copied().collect();
        close(pos(5.0, &desc, -1.0, -2.0), 9.0);
        close(pos(7.0, &desc, -1.0, -2.0), 5.0);
        close(pos(7.1, &desc, -1.0, -2.0), 3.0);
        close(pos(7.1, &desc, 1.0, -2.0), 2.0);
        is_err(pos(7.1, &desc, 0.0, -2.0), CellError::NA);
        // Preserve the old exact-only descending tie behavior; the cached cases use ±1.
        close(pos(7.0, &desc, 0.0, -2.0), 3.0);
        // Wildcard (and regex) matching has no binary search.
        is_err(ev("XMATCH", vec![t("a*"), rf(arr(vec![vec![tv("ab")]])), n(2.0), n(2.0)]), CellError::Value);
        is_err(ev("XMATCH", vec![t("a*"), rf(arr(vec![vec![tv("ab")]])), n(2.0), n(-2.0)]), CellError::Value);
    }

    /// Excel's cached results in a public test workbook: the linear next smaller / next larger
    /// compares across types in sort order, and a blank needle finds the first (or last) blank.
    #[test]
    fn xlookup_cross_type_and_blank_needle() {
        let keys = arr(vec![vec![nv(2.0)], vec![nv(5.0)], vec![nv(4.0)], vec![nv(5.0)], vec![nv(3.0)], vec![Value::Bool(true)], vec![tv("ala")]]);
        let vals = arr(["a", "b", "c", "d", "e", "f", "g"].iter().map(|s| vec![tv(s)]).collect());
        let look = |x: crate::Arg, mm: f64| ev("XLOOKUP", vec![x, rf(keys.clone()), rf(vals.clone()), empty(), n(mm)]);
        is_text(look(b(false), -1.0), "g");
        is_text(look(n(10.0), 1.0), "g");
        is_text(look(t("qwerty"), 1.0), "f");
        is_text(look(b(false), 1.0), "f");
        is_err(look(n(1.0), -1.0), CellError::NA);
        let gappy = arr(vec![vec![nv(2.0)], vec![Value::Empty], vec![nv(3.0)], vec![Value::Empty]]);
        close(ev("XMATCH", vec![empty(), rf(gappy.clone())]), 2.0);
        close(ev("XMATCH", vec![empty(), rf(gappy), n(0.0), n(-1.0)]), 4.0);
        let letters = arr(vec![vec![tv("a")], vec![tv("b")], vec![Value::Empty]]);
        close(ev("XMATCH", vec![empty(), rf(letters), n(1.0), n(2.0)]), 3.0);
    }

    /// Regex mode 3 matches a pattern anywhere in text entries. Excel's cached results in a public
    /// test workbook.
    #[test]
    fn xmatch_regex_mode() {
        let names =
            arr(["Albania", "Indonesia", "India", "Germany", "Spain", "Venezuela", "Italy", "Francialy"].iter().map(|s| vec![tv(s)]).collect());
        close(ev("XMATCH", vec![t("[A-Z][a-z]+y"), rf(names.clone()), n(3.0), n(1.0)]), 4.0);
        close(ev("XMATCH", vec![t("[A-Z][a-z]+y"), rf(names), n(3.0), n(-1.0)]), 8.0);
        is_err(ev("XMATCH", vec![n(42.0), rf(arr(vec![vec![tv("apple")], vec![tv("bannana")]])), n(3.0)]), CellError::NA);
    }

    #[test]
    fn xmatch() {
        let v = col(&[10.0, 20.0, 30.0]);
        close(ev("XMATCH", vec![n(20.0), rf(v.clone())]), 2.0);
        is_err(ev("XMATCH", vec![n(25.0), rf(v.clone())]), CellError::NA);
        close(ev("XMATCH", vec![n(25.0), rf(v.clone()), n(1.0)]), 3.0);
        close(ev("XMATCH", vec![n(25.0), rf(v.clone()), n(-1.0)]), 2.0);
        close(ev("XMATCH", vec![n(30.0), rf(v.clone()), n(0.0), n(2.0)]), 3.0);
        close(ev("XMATCH", vec![t("a?c"), av(arr(vec![vec![tv("xyz"), tv("abc")]])), n(2.0)]), 2.0);
        let r = ev("XMATCH", vec![av(row(&[30.0, 10.0])), rf(v)]);
        assert_eq!(rows_of(&r), vec![vec![nv(3.0), nv(1.0)]]);
    }

    /// A reference to a blank cell is a blank lookup value, not numeric zero, for XMATCH and
    /// XLOOKUP: it finds a blank entry and misses numbers. MATCH keeps Excel's zero coercion (#4044).
    #[test]
    fn xmatch_and_xlookup_treat_a_blank_reference_as_blank() {
        let numbers = || av(row(&[0.0, 1.0, 3.0]));
        let blank = || Arg::reference(Value::Empty);
        is_err(ev("XMATCH", vec![blank(), numbers()]), CellError::NA);
        close(ev("XMATCH", vec![blank(), rf(arr(vec![vec![Value::Empty], vec![nv(2.0)]]))]), 1.0);
        let keys = || rf(col(&[0.0, 1.0, 3.0]));
        let values = || av(col(&[10.0, 20.0, 30.0]));
        close(ev("XLOOKUP", vec![blank(), keys(), values(), n(999.0), n(0.0)]), 999.0);
        // Binary exact search (search mode 2 ascending, -2 descending) does not coerce the blank
        // needle to zero either: {0} has no blank entry, {0;blank} has one last.
        let zero = || rf(col(&[0.0]));
        let zero_then_blank = || rf(arr(vec![vec![nv(0.0)], vec![Value::Empty]]));
        let just_blank = || rf(arr(vec![vec![Value::Empty]]));
        for mode in [2.0, -2.0] {
            is_err(ev("XMATCH", vec![blank(), zero(), n(0.0), n(mode)]), CellError::NA);
            close(ev("XMATCH", vec![blank(), zero_then_blank(), n(0.0), n(mode)]), 2.0);
            close(ev("XMATCH", vec![blank(), just_blank(), n(0.0), n(mode)]), 1.0);
            close(ev("XLOOKUP", vec![blank(), zero(), av(col(&[10.0])), n(999.0), n(0.0), n(mode)]), 999.0);
            close(ev("XLOOKUP", vec![blank(), just_blank(), av(col(&[10.0])), n(999.0), n(0.0), n(mode)]), 10.0);
            // The approximate binary modes (-1 next smaller, 1 next larger) still take a present
            // exact blank before their fallback, in both search directions.
            for mm in [-1.0, 1.0] {
                close(ev("XMATCH", vec![blank(), just_blank(), n(mm), n(mode)]), 1.0);
                close(ev("XMATCH", vec![blank(), zero_then_blank(), n(mm), n(mode)]), 2.0);
                close(ev("XLOOKUP", vec![blank(), just_blank(), av(col(&[10.0])), n(999.0), n(mm), n(mode)]), 10.0);
                close(ev("XLOOKUP", vec![blank(), zero_then_blank(), av(col(&[10.0, 20.0])), n(999.0), n(mm), n(mode)]), 20.0);
                // Without a blank entry the approximate probes must not read the blank as zero.
                is_err(ev("XMATCH", vec![blank(), zero(), n(mm), n(mode)]), CellError::NA);
                close(ev("XLOOKUP", vec![blank(), zero(), av(col(&[10.0])), n(999.0), n(mm), n(mode)]), 999.0);
            }
        }
        // Controls: numeric zero is still a key, and an omitted/written blank also looks for a
        // blank entry (Excel's cached results: XLOOKUP(,L:L,M:M,,1,2)).
        close(ev("XMATCH", vec![n(0.0), numbers()]), 1.0);
        close(ev("XLOOKUP", vec![n(0.0), keys(), values(), n(999.0), n(0.0)]), 10.0);
        is_err(ev("XMATCH", vec![n(0.0), just_blank(), n(0.0), n(2.0)]), CellError::NA);
        is_err(ev("XMATCH", vec![empty(), zero(), n(0.0), n(2.0)]), CellError::NA);
        close(ev("MATCH", vec![blank(), numbers(), n(0.0)]), 1.0);
        is_err(ev("XMATCH", vec![empty(), numbers()]), CellError::NA);
    }

    /// Lookups compare numbers exactly, unlike `=` (15 significant digits). Observed in Excel 365.
    #[test]
    fn lookups_compare_numbers_exactly() {
        let e = 0.1 + 0.2;
        let one = || rf(col(&[e]));
        // Exact modes miss a key one bit away.
        is_err(ev("MATCH", vec![n(0.3), one(), n(0.0)]), CellError::NA);
        is_err(ev("VLOOKUP", vec![n(0.3), one(), n(1.0), b(false)]), CellError::NA);
        is_err(ev("XMATCH", vec![n(0.3), one()]), CellError::NA);
        close(ev("MATCH", vec![n(0.3), rf(col(&[e, 0.3])), n(0.0)]), 2.0);
        close(ev("MATCH", vec![n(e), rf(col(&[e, 0.3])), n(0.0)]), 1.0);
        is_err(ev("MATCH", vec![n(100.0), rf(col(&[100.0 + 1e-14])), n(0.0)]), CellError::NA);
        // 0 and -0 are still the same key.
        close(ev("MATCH", vec![n(-0.0), rf(col(&[0.0])), n(0.0)]), 1.0);
        // Approximate modes: 0.3 sorts below 0.30000000000000004.
        is_err(ev("MATCH", vec![n(0.3), one(), n(1.0)]), CellError::NA);
        close(ev("MATCH", vec![n(0.3), one(), n(-1.0)]), 1.0);
        is_err(ev("LOOKUP", vec![n(0.3), one()]), CellError::NA);
        is_err(ev("XMATCH", vec![n(0.3), one(), n(-1.0)]), CellError::NA);
        close(ev("XMATCH", vec![n(0.3), one(), n(1.0)]), 1.0);
        // The bisection stops on 0.3 and doesn't run on into the next entry.
        let list = || rf(col(&[0.1, 0.2, 0.3, e, 0.4]));
        close(ev("MATCH", vec![n(0.3), list(), n(1.0)]), 3.0);
        close(ev("MATCH", vec![n(e), list(), n(1.0)]), 4.0);
        close(ev("XMATCH", vec![n(0.3), list(), n(0.0), n(2.0)]), 3.0);
        close(ev("XMATCH", vec![n(e), list(), n(0.0), n(2.0)]), 4.0);
        let asc = || rf(col(&[0.1, e, 0.5]));
        let desc = || rf(col(&[0.5, e, 0.1]));
        close(ev("MATCH", vec![n(0.3), asc(), n(1.0)]), 1.0);
        close(ev("MATCH", vec![n(0.3), desc(), n(-1.0)]), 2.0);
        is_err(ev("XMATCH", vec![n(0.3), asc(), n(0.0), n(2.0)]), CellError::NA);
        close(ev("XMATCH", vec![n(0.3), asc(), n(-1.0), n(2.0)]), 1.0);
        close(ev("XMATCH", vec![n(0.3), asc(), n(1.0), n(2.0)]), 2.0);
        close(ev("XMATCH", vec![n(0.3), desc(), n(-1.0), n(-2.0)]), 3.0);
        close(ev("XMATCH", vec![n(0.3), asc(), n(-1.0)]), 1.0);
        close(ev("XMATCH", vec![n(0.3), asc(), n(1.0)]), 2.0);
    }

    #[test]
    fn index() {
        let t3 = table_rows3();
        is_text(ev("INDEX", vec![rf(t3.clone()), n(2.0), n(2.0)]), "two");
        close(ev("INDEX", vec![rf(t3.clone()), n(3.0), n(3.0)]), 30.0);
        assert_eq!(rows_of(&ev("INDEX", vec![rf(t3.clone()), n(0.0), n(3.0)])), vec![vec![nv(10.0)], vec![nv(20.0)], vec![nv(30.0)]]);
        assert_eq!(rows_of(&ev("INDEX", vec![rf(t3.clone()), n(1.0), n(0.0)])), vec![vec![nv(1.0), tv("one"), nv(10.0)]]);
        assert_eq!(rows_of(&ev("INDEX", vec![rf(t3.clone()), n(1.0)])), vec![vec![nv(1.0), tv("one"), nv(10.0)]]);
        is_err(ev("INDEX", vec![rf(t3.clone()), n(4.0), n(1.0)]), CellError::Ref);
        is_err(ev("INDEX", vec![rf(t3.clone()), n(1.0), n(4.0)]), CellError::Ref);
        is_err(ev("INDEX", vec![rf(t3), n(-1.0), n(1.0)]), CellError::Value);
        close(ev("INDEX", vec![av(row(&[5.0, 6.0, 7.0])), n(2.0)]), 6.0);
        close(ev("INDEX", vec![av(col(&[5.0, 6.0, 7.0])), n(3.0)]), 7.0);
        close(ev("INDEX", vec![n(9.0), n(1.0), n(1.0)]), 9.0);
        let r = ev("INDEX", vec![av(col(&[5.0, 6.0, 7.0])), av(row(&[3.0, 1.0]))]);
        assert_eq!(rows_of(&r), vec![vec![nv(7.0), nv(5.0)]]);
    }

    #[test]
    fn shape_and_address() {
        close(ev("ROWS", vec![rf(table())]), 4.0);
        close(ev("COLUMNS", vec![rf(table())]), 3.0);
        close(ev("ROWS", vec![n(1.0)]), 1.0);
        let tr = ev("TRANSPOSE", vec![av(row(&[1.0, 2.0, 3.0]))]);
        assert_eq!(rows_of(&tr), vec![vec![nv(1.0)], vec![nv(2.0)], vec![nv(3.0)]]);
        is_text(ev("ADDRESS", vec![n(1.0), n(1.0)]), "$A$1");
        is_text(ev("ADDRESS", vec![n(2.0), n(3.0), n(2.0)]), "C$2");
        is_text(ev("ADDRESS", vec![n(2.0), n(3.0), n(3.0)]), "$C2");
        is_text(ev("ADDRESS", vec![n(2.0), n(28.0), n(4.0)]), "AB2");
        is_text(ev("ADDRESS", vec![n(2.0), n(3.0), n(1.0), b(false)]), "R2C3");
        is_text(ev("ADDRESS", vec![n(2.0), n(3.0), n(4.0), b(false)]), "R[2]C[3]");
        is_text(ev("ADDRESS", vec![n(1.0), n(1.0), n(1.0), b(true), t("Sheet1")]), "Sheet1!$A$1");
        is_text(ev("ADDRESS", vec![n(1.0), n(1.0), n(1.0), b(true), t("My Sheet")]), "'My Sheet'!$A$1");
        // Observed in Excel (FormulaEvalTestData) and Microsoft's ADDRESS examples; the last
        // case follows from the quoting rule for sheet names.
        let cases: [(f64, f64, f64, bool, &str, &str); 4] = [
            (2.0, 3.0, 3.0, true, "[Book1]Sheet1", "[Book1]Sheet1!$C2"),
            (2.0, 3.0, 1.0, false, "[Book1]Sheet1", "[Book1]Sheet1!R2C3"),
            (2.0, 3.0, 1.0, false, "EXCEL SHEET", "'EXCEL SHEET'!R2C3"),
            (1.0, 1.0, 1.0, true, "[My Book]Sheet1", "'[My Book]Sheet1'!$A$1"),
        ];
        for (r, c, abs, a1, sheet, want) in cases {
            is_text(ev("ADDRESS", vec![n(r), n(c), n(abs), b(a1), t(sheet)]), want);
        }
        // Sheet names that read as a cell or an R1C1 reference, or start with a dot, are quoted;
        // off-sheet cells and booleans are not (#1458).
        for (sheet, want) in
            [("A1", "'A1'!$A$1"), ("R1C1", "'R1C1'!$A$1"), ("RC", "'RC'!$A$1"), (".x", "'.x'!$A$1"), ("XFE1", "XFE1!$A$1"), ("TRUE", "TRUE!$A$1")]
        {
            is_text(ev("ADDRESS", vec![n(1.0), n(1.0), n(1.0), b(true), t(sheet)]), want);
        }
        is_text(ev("ADDRESS", vec![n(1048576.0), n(16384.0)]), "$XFD$1048576");
        is_err(ev("ADDRESS", vec![n(0.0), n(1.0)]), CellError::Value);
        is_err(ev("ADDRESS", vec![n(1.0), n(16385.0)]), CellError::Value);
        is_err(ev("ADDRESS", vec![n(1.0), n(1.0), n(5.0)]), CellError::Value);
    }
}
