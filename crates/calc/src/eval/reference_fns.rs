use super::array::{operator_compare, operator_number};
use super::format::{cell_format_code, r1c1_to_a1};
use super::{Area, Arg, Array, CellError, Ev, Evaluator, Expr, FnCtx, MAX_CELLS, Value, err, linked_parts};
use gridcraft_core::{CellRef, MAX_COLS, MAX_ROWS, RangeRef};
use std::sync::Arc;

/// How many entries an approximate search over the keys of `area`, read as `keys`, runs over:
/// a range of a linked workbook is as long as written, its cells past the saved ones blank
/// (`[1]Data!A:A` is a whole column, not the saved block); any other range as read.
fn search_len(area: &Area, keys: &Area, vertical: bool) -> usize {
    let r = if linked_parts(area.sheet).is_some() { area.range } else { keys.range };
    (if vertical { r.height() } else { r.width() }) as usize
}

impl<'h> Evaluator<'h> {
    /// Whole-line coordinates follow value reads only when the requested axis reaches the grid
    /// edge, so `(7:7<>"")*COLUMN(7:7)` lines up. A bounded axis such as `ROW(1:175)` has
    /// exactly the requested coordinates regardless of the perpendicular used extent.
    pub(super) fn trim_lines(&mut self, a: &Area, is_row: bool) -> RangeRef {
        let line = a.range.is_full_cols() || a.range.is_full_rows();
        let axis_at_edge = if is_row { a.range.end.row == MAX_ROWS - 1 } else { a.range.end.col == MAX_COLS - 1 };
        if line && axis_at_edge { self.read_range(a) } else { a.range }
    }
    pub(super) fn offset(&mut self, args: &[Expr]) -> Ev {
        self.host.note_volatile();
        if args.len() < 3 || args.len() > 5 {
            return err(CellError::Value);
        }
        let base = match self.eval(&args[0]) {
            // OFFSET needs the source workbook open: a closed linked one hands it values, not a
            // reference, which is `#VALUE!` as for the *IF(S) range parameters.
            Ev::R(a) if a.len() == 1 && linked_parts(a[0].sheet).is_none() => a[0],
            Ev::V(Value::Error(e)) => return err(e),
            _ => return err(CellError::Value),
        };
        let rows = match self.arg_num(args, 1, 0.0) {
            Ok(n) => n.trunc() as i64,
            Err(e) => return err(e),
        };
        let cols = match self.arg_num(args, 2, 0.0) {
            Ok(n) => n.trunc() as i64,
            Err(e) => return err(e),
        };
        // Excel accepts a positive fractional width below one as one column; apply the same minimum to height.
        let size = |n: f64| if n > 0.0 && n < 1.0 { 1 } else { n.trunc() as i64 };
        let h = match self.arg_num(args, 3, base.range.height() as f64) {
            Ok(n) => size(n),
            Err(e) => return err(e),
        };
        let w = match self.arg_num(args, 4, base.range.width() as f64) {
            Ok(n) => size(n),
            Err(e) => return err(e),
        };
        if h == 0 || w == 0 {
            return err(CellError::Ref);
        }
        let r0 = (base.range.start.row as i64).saturating_add(rows);
        let c0 = (base.range.start.col as i64).saturating_add(cols);
        let (r0, r1) = if h > 0 { (r0, r0.saturating_add(h - 1)) } else { (r0.saturating_add(h + 1), r0) };
        let (c0, c1) = if w > 0 { (c0, c0.saturating_add(w - 1)) } else { (c0.saturating_add(w + 1), c0) };
        if r0 < 0 || c0 < 0 || r1 >= MAX_ROWS as i64 || c1 >= MAX_COLS as i64 {
            return err(CellError::Ref);
        }
        Ev::R(vec![Area { sheet: base.sheet, range: RangeRef::new(CellRef::new(r0 as u32, c0 as u32), CellRef::new(r1 as u32, c1 as u32)) }])
    }

    pub(super) fn indirect(&mut self, args: &[Expr]) -> Ev {
        self.host.note_volatile();
        if args.is_empty() || args.len() > 2 {
            return err(CellError::Value);
        }
        let text = match self.arg_val(args, 0).map(|v| v.scalar().to_text()) {
            Some(Ok(t)) => t,
            Some(Err(e)) => return err(e),
            None => return err(CellError::Value),
        };
        // An a1 left empty (`INDIRECT("R2C2",)`) is FALSE, like any blank; text other than TRUE
        // or FALSE is #VALUE! and an error is that error (Excel 365).
        let a1 = match args.get(1) {
            None => true,
            Some(Expr::Missing) => false,
            Some(e) => match self.value(e).scalar().to_bool() {
                Ok(b) => b,
                Err(e) => return err(e),
            },
        };
        // With a1 = FALSE, text that isn't R1C1 can still be a name, but never an A1 reference.
        let (text, a1_ok) = if a1 {
            (text, true)
        } else {
            match r1c1_to_a1(&text, self.at) {
                Ok(Some(a1_text)) => (a1_text, true),
                Ok(None) => (text, false),
                Err(e) => return err(e),
            }
        };
        match gridcraft_formula::parse(&text) {
            Ok(Expr::Ref(_)) if !a1_ok => err(CellError::Ref),
            Ok(e @ (Expr::Ref(_) | Expr::Name(_) | Expr::Struct(_))) => {
                let saved_shift = std::mem::take(&mut self.shift);
                let res = match self.eval(&e) {
                    // INDIRECT reads another workbook only while it is open (Microsoft's INDIRECT
                    // documentation): `#REF!` for a linked one.
                    Ev::R(a) if a.iter().all(|x| linked_parts(x.sheet).is_none()) => Ev::R(a),
                    _ => err(CellError::Ref),
                };
                self.shift = saved_shift;
                res
            }
            _ => err(CellError::Ref),
        }
    }

    pub(super) fn index(&mut self, args: &[Expr]) -> Ev {
        if args.is_empty() || args.len() > 4 {
            return err(CellError::Value);
        }
        let src = self.eval(&args[0]);
        let mut arg = |i: usize| match args.get(i) {
            None | Some(Expr::Missing) => None,
            Some(e) => Some(self.value(e)),
        };
        let (rows, cols) = (arg(1), arg(2));
        let area_n = match self.arg_num(args, 3, 1.0) {
            Ok(n) => n.trunc() as i64,
            Err(e) => return err(e),
        };
        let two = args.len() == 2;
        let num = |v: &Option<Value>| v.as_ref().map_or(Ok(0.0), |v| v.to_number()).map(|n| n.trunc() as i64);
        // Arrays of positions pick a value for each: INDEX(A1:C10,{1;2},{1,3}) is 2×2.
        if let (Some(Value::Array(_)), _) | (_, Some(Value::Array(_))) = (&rows, &cols) {
            let as_array = |v: &Option<Value>| match v {
                Some(Value::Array(a)) => Arc::clone(a),
                Some(v) => Arc::new(Array::scalar(v.clone())),
                None => Arc::new(Array::scalar(Value::Number(0.0))),
            };
            let (ra, ca) = (as_array(&rows), as_array(&cols));
            let (h, w) = (ra.rows.max(ca.rows), ra.cols.max(ca.cols));
            if (h as u64).saturating_mul(w as u64) > MAX_CELLS {
                return err(CellError::Num);
            }
            let mut out = Vec::with_capacity(h * w);
            for r in 0..h {
                for c in 0..w {
                    let pos = (num(&Some(ra.get_broadcast(r, c))), num(&Some(ca.get_broadcast(r, c))));
                    let v = match pos {
                        // A position that picks several cells is #CALC!. That is decided from the
                        // shape: reading the block first, for every position, let a short formula
                        // read one large range over and over only to discard it.
                        (Ok(row), Ok(col)) if area_n == 1 && index_picks_several_values(&src, row, col, two) => Value::Error(CellError::Calc),
                        (Ok(row), Ok(col)) => {
                            let one = self.index_one(src.clone(), row, col, area_n, two);
                            let cells = match &one {
                                Ev::R(areas) => match areas.as_slice() {
                                    [a] => self.area_cells(a),
                                    _ => 0,
                                },
                                _ => 0,
                            };
                            if cells > MAX_CELLS {
                                // As reading it would answer.
                                Value::Error(CellError::Num)
                            } else if cells > 1 {
                                Value::Error(CellError::Calc)
                            } else {
                                match self.deref(one) {
                                    Value::Array(a) if a.rows * a.cols > 1 => Value::Error(CellError::Calc),
                                    v => v.scalar(),
                                }
                            }
                        }
                        (Err(e), _) | (_, Err(e)) => Value::Error(e),
                    };
                    out.push(v);
                }
            }
            return Ev::V(Array::new(h, w, out).map(Value::from).unwrap_or(Value::Error(CellError::Value)));
        }
        let (row, col) = match (num(&rows), num(&cols)) {
            (Ok(r), Ok(c)) => (r, c),
            (Err(e), _) | (_, Err(e)) => return err(e),
        };
        self.index_one(src, row, col, area_n, two)
    }

    /// Cells that reading `a` gives: its own size, or for a large block the part inside the
    /// sheet's used range (what [`Evaluator::area_value`] reads).
    fn area_cells(&mut self, a: &Area) -> u64 {
        if a.range.is_single() {
            return 1;
        }
        let r = self.read_range(a);
        u64::from(r.height()) * u64::from(r.width())
    }

    /// INDEX for one row and column position (0 = the whole column or row).
    fn index_one(&mut self, src: Ev, row: i64, col: i64, area_n: i64, two_args: bool) -> Ev {
        if row < 0 || col < 0 {
            return err(CellError::Value);
        }
        match src {
            Ev::R(areas) => {
                let area = usize::try_from((area_n as u64).saturating_sub(1)).ok();
                let Some(a) = area.and_then(|i| areas.get(i)).copied() else { return err(CellError::Ref) };
                let r = a.range;
                // A single row or column with one index picks along it. An area with several rows
                // and columns needs both: `INDEX(A1:C3,2)` is #REF! in Excel (an empty third
                // argument, `INDEX(A1:C3,2,)`, still means the whole row). Arrays differ:
                // `INDEX({1,2;3,4},2)` is the row.
                if two_args && r.height() > 1 && r.width() > 1 {
                    return err(CellError::Ref);
                }
                let (row, col) = if two_args && r.height() == 1 { (1, row) } else { (row, col) };
                if row as u64 > r.height() as u64 || col as u64 > r.width() as u64 {
                    return err(CellError::Ref);
                }
                let (r0, r1) = if row == 0 { (r.start.row, r.end.row) } else { (r.start.row + row as u32 - 1, r.start.row + row as u32 - 1) };
                let (c0, c1) = if col == 0 { (r.start.col, r.end.col) } else { (r.start.col + col as u32 - 1, r.start.col + col as u32 - 1) };
                Ev::R(vec![Area { sheet: a.sheet, range: RangeRef::new(CellRef::new(r0, c0), CellRef::new(r1, c1)) }])
            }
            Ev::V(Value::Array(arr)) if area_n == 1 => {
                let (row, col) = if two_args && arr.rows == 1 { (1, row) } else { (row, col) };
                if row as usize > arr.rows || col as usize > arr.cols {
                    return err(CellError::Ref);
                }
                match (row, col) {
                    (0, 0) => Ev::V(Value::Array(arr)),
                    (0, c) => Ev::V(Array::column((0..arr.rows).map(|r| arr.get(r, c as usize - 1).cloned().unwrap_or_default()).collect()).into()),
                    (r, 0) => Ev::V(Array::row((0..arr.cols).map(|c| arr.get(r as usize - 1, c).cloned().unwrap_or_default()).collect()).into()),
                    (r, c) => Ev::V(arr.get(r as usize - 1, c as usize - 1).cloned().unwrap_or(Value::Error(CellError::Ref))),
                }
            }
            Ev::V(Value::Error(e)) => err(e),
            // An array or value is a single area: any other area_num is #REF! (Excel 365:
            // `INDEX({1,2,3},1,0,2)` is #REF!).
            Ev::V(_) if area_n != 1 => err(CellError::Ref),
            Ev::V(v) => {
                if row <= 1 && col <= 1 {
                    Ev::V(v)
                } else {
                    err(CellError::Ref)
                }
            }
            Ev::L(_) => err(CellError::Value),
        }
    }

    /// XLOOKUP whose result range is a reference returns a reference, as in Excel, so that it can
    /// end a range (`SUM(XLOOKUP(a,…):XLOOKUP(b,…))`) or feed CELL. Everything else (arrays of
    /// lookup values, array arguments, errors) goes to the library function.
    pub(super) fn xlookup(&mut self, args: &[Expr]) -> Ev {
        if (3..=6).contains(&args.len())
            && let Some(spec) = gridcraft_functions::lookup("XMATCH")
        {
            let ev0 = self.eval(&args[0]);
            let ev1 = self.eval(&args[1]);
            let ev2 = self.eval(&args[2]);
            if let (Ev::R(look), Ev::R(ret)) = (&ev1, &ev2)
                && let ([l], [r]) = (look.as_slice(), ret.as_slice())
            {
                let (l, r) = (*l, *r);
                let vertical = l.range.width() == 1 && l.range.height() > 1;
                let horizontal = l.range.height() == 1 && l.range.width() > 1;
                let same_len = if vertical { r.range.height() == l.range.height() } else { r.range.width() == l.range.width() };
                if !(vertical || horizontal) || !same_len {
                    return self.builtin_with_pre("XLOOKUP", args, vec![(0, ev0), (1, ev1), (2, ev2)]);
                }
                let from_ref = matches!(&ev0, Ev::R(_));
                let key = self.deref(ev0);
                if !matches!(key, Value::Array(_)) {
                    let blank_value = !from_ref && key.is_empty() && !matches!(args[0], Expr::Missing);
                    let mut xargs = vec![Arg { value: key, from_ref, blank_value, full_shape: None }, Arg::reference(self.area_value(&l))];
                    // An empty match_mode before a given search_mode is the default (0), not the end.
                    let given = |i: usize| args.get(i).is_some_and(|e| !matches!(e, Expr::Missing));
                    let last = if given(5) {
                        5
                    } else if given(4) {
                        4
                    } else {
                        3
                    };
                    for i in 4..=last {
                        match args.get(i) {
                            Some(Expr::Missing) | None => xargs.push(Arg::val(Value::Number(0.0))),
                            Some(e) => {
                                let value = self.value(e);
                                let blank_value = value == Value::Empty;
                                xargs.push(Arg { value, from_ref: false, blank_value, full_shape: None });
                            }
                        }
                    }
                    let mut ctx = FnCtx { ev: self, criteria: None, lambda: None };
                    return match gridcraft_functions::call(spec, &xargs, &mut ctx) {
                        Value::Number(p) if p >= 1.0 => {
                            let k = p as u32 - 1;
                            let range = if vertical {
                                RangeRef::new(
                                    CellRef::new(r.range.start.row + k, r.range.start.col),
                                    CellRef::new(r.range.start.row + k, r.range.end.col),
                                )
                            } else {
                                RangeRef::new(
                                    CellRef::new(r.range.start.row, r.range.start.col + k),
                                    CellRef::new(r.range.end.row, r.range.start.col + k),
                                )
                            };
                            Ev::R(vec![Area { sheet: r.sheet, range }])
                        }
                        Value::Error(CellError::NA) if args.get(3).is_some_and(|e| !matches!(e, Expr::Missing)) => self.eval(&args[3]),
                        Value::Error(e) => err(e),
                        _ => err(CellError::Value),
                    };
                }
                return self.builtin_with_pre("XLOOKUP", args, vec![(0, Ev::V(key)), (1, ev1), (2, ev2)]);
            }
            return self.builtin_with_pre("XLOOKUP", args, vec![(0, ev0), (1, ev1), (2, ev2)]);
        }
        self.builtin("XLOOKUP", args)
    }

    /// Indexed fast path for `FILTER(array, include, [if_empty])` when `include` is one or more
    /// `*`-multiplied equality clauses (`(col1=k1)*(col2=k2)...`) over column ranges: uses the
    /// cached array's `TextIndex` / `CriteriaNumberIndex` to inspect only matching rows instead of
    /// allocating and scanning full-column boolean/numeric arrays per row.
    pub(super) fn filter_call(&mut self, args: &[Expr]) -> Ev {
        // The indexes implement standard equality, not Lotus's mixed-type coercion.
        if self.transition || !(2..=3).contains(&args.len()) {
            return self.builtin("FILTER", args);
        }
        let mut eq_clauses: Vec<(&Expr, &Expr)> = Vec::new();
        let mut stack: Vec<&Expr> = vec![&args[1]];
        let mut ok_shape = true;
        while let Some(mut node) = stack.pop() {
            while let Expr::Paren(inner) = node {
                node = inner;
            }
            match node {
                Expr::Binary(gridcraft_formula::BinOp::Mul, a, b) => {
                    stack.push(b);
                    stack.push(a);
                }
                Expr::Binary(gridcraft_formula::BinOp::Eq, a, b) => {
                    eq_clauses.push((a, b));
                }
                _ => {
                    ok_shape = false;
                    break;
                }
            }
        }
        if !ok_shape || eq_clauses.is_empty() {
            return self.builtin("FILTER", args);
        }
        // The indexed path can fall back after evaluating any clause. Leave expressions that
        // can observe another evaluation to the builtin, before evaluating any include operand.
        if eq_clauses.iter().any(|&(a, b)| filter_operand_may_be_volatile(a, &self.env) || filter_operand_may_be_volatile(b, &self.env)) {
            return self.builtin("FILTER", args);
        }
        let ev0 = self.eval(&args[0]);
        let v0 = self.deref(ev0);
        let Value::Array(src) = &v0 else {
            return self.builtin_with_pre("FILTER", args, vec![(0, Ev::V(v0))]);
        };
        if src.rows < 64 {
            return self.builtin_with_pre("FILTER", args, vec![(0, Ev::V(v0))]);
        }
        let mut pairs: Vec<(Arc<Array>, Value)> = Vec::with_capacity(eq_clauses.len());
        for &(lhs_e, rhs_e) in &eq_clauses {
            let lv = self.value(lhs_e);
            let rv = self.value(rhs_e);
            let (col_arr, key) = match (lv, rv) {
                (Value::Array(arr), key) if !matches!(key, Value::Array(_) | Value::Error(_)) => (arr, key),
                (key, Value::Array(arr)) if !matches!(key, Value::Array(_) | Value::Error(_)) => (arr, key),
                _ => return self.builtin_with_pre("FILTER", args, vec![(0, Ev::V(v0))]),
            };
            if col_arr.cols != 1 || col_arr.rows != src.rows || col_arr.has_errors() {
                return self.builtin_with_pre("FILTER", args, vec![(0, Ev::V(v0))]);
            }
            pairs.push((col_arr, key));
        }
        let mut best: Option<(usize, &[u32], bool)> = None;
        for (idx, (col_arr, key)) in pairs.iter().enumerate() {
            let (pos_opt, needs_verify) = match key {
                Value::Text(t) if !t.is_empty() => (col_arr.text_positions(t), false),
                Value::Number(n) if *n != 0.0 && n.is_finite() => (col_arr.criteria_number_positions(*n), true),
                Value::Empty => (col_arr.empty_eq_positions(), false),
                Value::Text(_) | Value::Number(_) | Value::Bool(false) => (col_arr.empty_eq_positions(), true),
                _ => (None, false),
            };
            if let Some(pos) = pos_opt
                && best.as_ref().is_none_or(|(_, prev, _)| pos.len() < prev.len())
            {
                best = Some((idx, pos, needs_verify));
                if pos.is_empty() {
                    break;
                }
            }
        }
        let Some((best_idx, candidates, best_needs_verify)) = best else {
            return self.builtin_with_pre("FILTER", args, vec![(0, Ev::V(v0))]);
        };
        let mut matched_rows: Vec<usize> = Vec::with_capacity(candidates.len().min(64));
        'cand: for &pos in candidates {
            let r = pos as usize;
            if best_needs_verify {
                let v = pairs[best_idx].0.data.get(r).unwrap_or(&Value::Empty);
                if gridcraft_core::compare(v, &pairs[best_idx].1) != std::cmp::Ordering::Equal {
                    continue 'cand;
                }
            }
            for (pi, (col_arr, key)) in pairs.iter().enumerate() {
                if pi != best_idx {
                    let v = col_arr.data.get(r).unwrap_or(&Value::Empty);
                    if gridcraft_core::compare(v, key) != std::cmp::Ordering::Equal {
                        continue 'cand;
                    }
                }
            }
            matched_rows.push(r);
        }
        if matched_rows.is_empty() {
            return match args.get(2) {
                Some(e) if !matches!(e, Expr::Missing) => Ev::V(self.value(e)),
                _ => err(CellError::Calc),
            };
        }
        let cols = src.cols;
        let mut out = Vec::with_capacity(matched_rows.len().saturating_mul(cols));
        for r in matched_rows {
            let base = r * cols;
            if let Some(slice) = src.data.get(base..base + cols) {
                out.extend_from_slice(slice);
            }
        }
        let rows = out.len() / cols.max(1);
        Ev::V(Array::new(rows, cols, out).map(Value::from).unwrap_or(Value::Error(CellError::Value)))
    }

    /// `VLOOKUP` and `HLOOKUP` over a single-area reference: evaluates only the key column (or
    /// row) and the matched result cell(s), never unused columns or unmatched rows of
    /// `table_array`. This avoids both O(rows * cols) array copies on wide tables and false
    /// `#CIRC!` cycles through columns `col_index_num` never reads.
    pub(super) fn vh_lookup(&mut self, vertical: bool, args: &[Expr]) -> Ev {
        if (3..=4).contains(&args.len()) {
            let ev0 = self.eval(&args[0]);
            let ev1 = self.eval(&args[1]);
            if let Ev::R(areas) = &ev1
                && let [area] = areas.as_slice()
            {
                let area = *area;
                let v0 = self.deref(ev0);
                let e2 = self.eval(&args[2]);
                let r2 = matches!(e2, Ev::R(_));
                let v2 = self.deref(e2);
                let e3 = args.get(3).map(|e| self.eval(e));
                let r3 = matches!(e3, Some(Ev::R(_)));
                let v3 = e3.map(|e| self.deref(e));
                let max_len = if vertical { area.range.width() } else { area.range.height() } as usize;
                let linked = linked_parts(area.sheet).is_some();
                let (keys_val, len) = if self.linked_sheet(area.sheet).is_some_and(|s| s.unreadable()) {
                    (None, 0)
                } else {
                    let eff = self.read_range(&area);
                    let end = if vertical { CellRef::new(eff.end.row, eff.start.col) } else { CellRef::new(eff.start.row, eff.end.col) };
                    let key_area = Area { sheet: area.sheet, range: RangeRef::new(eff.start, end) };
                    (Some(self.area_value(&key_area)), search_len(&area, &key_area, vertical))
                };
                let read_hit = |this: &mut Self, pos: usize, idx: usize| -> Value {
                    let c = if vertical {
                        CellRef::new(area.range.start.row + pos as u32, area.range.start.col + idx as u32)
                    } else {
                        CellRef::new(area.range.start.row + idx as u32, area.range.start.col + pos as u32)
                    };
                    this.cell(area.sheet, c)
                };
                let lifted = matches!(v0, Value::Array(_)) || matches!(v2, Value::Array(_)) || matches!(v3, Some(Value::Array(_)));
                if !lifted {
                    return Ev::V(
                        match gridcraft_functions::vh_lookup_pos(
                            &v0,
                            keys_val.as_ref(),
                            (&v2, r2),
                            v3.as_ref().map(|v| (v, r3)),
                            max_len,
                            linked.then_some(len),
                        ) {
                            Ok((pos, idx)) => read_hit(self, pos, idx),
                            Err(e) => Value::Error(e),
                        },
                    );
                }
                let as_arr = |v: &Value| match v {
                    Value::Array(a) => Arc::clone(a),
                    v => Arc::new(Array::scalar(v.clone())),
                };
                let a0 = as_arr(&v0);
                let a2 = as_arr(&v2);
                let a3 = v3.as_ref().map(as_arr);
                let mut h = a0.rows.max(a2.rows);
                let mut w = a0.cols.max(a2.cols);
                if let Some(a) = &a3 {
                    h = h.max(a.rows);
                    w = w.max(a.cols);
                }
                if (h as u64).saturating_mul(w as u64) > MAX_CELLS {
                    return err(CellError::Num);
                }
                let mut out = Vec::with_capacity(h * w);
                for r in 0..h {
                    for c in 0..w {
                        let n0 = a0.get_broadcast(r, c);
                        let n2 = a2.get_broadcast(r, c);
                        let n3 = a3.as_ref().map(|a| a.get_broadcast(r, c));
                        let v = match gridcraft_functions::vh_lookup_pos(
                            &n0,
                            keys_val.as_ref(),
                            (&n2, r2),
                            n3.as_ref().map(|v| (v, r3)),
                            max_len,
                            linked.then_some(len),
                        ) {
                            Ok((pos, idx)) => read_hit(self, pos, idx),
                            Err(e) => Value::Error(e),
                        };
                        out.push(v);
                    }
                }
                return Ev::V(Array::new(h, w, out).map(Value::from).unwrap_or(Value::Error(CellError::Value)));
            }
            return self.builtin_with_pre(if vertical { "VLOOKUP" } else { "HLOOKUP" }, args, vec![(0, ev0), (1, ev1)]);
        }
        self.builtin(if vertical { "VLOOKUP" } else { "HLOOKUP" }, args)
    }

    /// `LOOKUP` over reference vector/array arguments: evaluates only the search vector and the
    /// single matched result cell.
    pub(super) fn lookup_call(&mut self, args: &[Expr]) -> Ev {
        if args.len() == 2 {
            let ev0 = self.eval(&args[0]);
            let ev1 = self.eval(&args[1]);
            if let Ev::R(areas) = &ev1
                && let [area] = areas.as_slice()
            {
                let area = *area;
                let v0 = self.deref(ev0);
                if !matches!(v0, Value::Array(_)) {
                    let eff = self.read_range(&area);
                    let wide = area.range.width() > area.range.height();
                    let key_area = Area {
                        sheet: area.sheet,
                        range: if wide {
                            RangeRef::new(eff.start, CellRef::new(eff.start.row, eff.end.col))
                        } else {
                            RangeRef::new(eff.start, CellRef::new(eff.end.row, eff.start.col))
                        },
                    };
                    let keys_val = self.area_value(&key_area);
                    let len = search_len(&area, &key_area, !wide);
                    return Ev::V(match gridcraft_functions::lookup_vec_pos(&v0, &keys_val, len) {
                        Ok(pos) => {
                            let c = if wide {
                                CellRef::new(area.range.end.row, area.range.start.col + pos as u32)
                            } else {
                                CellRef::new(area.range.start.row + pos as u32, area.range.end.col)
                            };
                            self.cell(area.sheet, c)
                        }
                        Err(e) => Value::Error(e),
                    });
                }
                return self.builtin_with_pre("LOOKUP", args, vec![(0, Ev::V(v0)), (1, ev1)]);
            }
            return self.builtin_with_pre("LOOKUP", args, vec![(0, ev0), (1, ev1)]);
        } else if args.len() == 3 {
            let ev0 = self.eval(&args[0]);
            let ev1 = self.eval(&args[1]);
            let ev2 = self.eval(&args[2]);
            if let (Ev::R(la), Ev::R(ra)) = (&ev1, &ev2)
                && let ([l], [r]) = (la.as_slice(), ra.as_slice())
            {
                let (l, r) = (*l, *r);
                let v0 = self.deref(ev0);
                if !matches!(v0, Value::Array(_)) {
                    let eff_l = self.read_range(&l);
                    let key_range = if l.range.height() == 1 || l.range.width() == 1 {
                        eff_l
                    } else {
                        RangeRef::new(eff_l.start, CellRef::new(eff_l.end.row, eff_l.start.col))
                    };
                    let key_len = key_range.count() as usize;
                    let key_area = Area { sheet: l.sheet, range: key_range };
                    let keys_val = self.area_value(&key_area);
                    let len = search_len(&l, &key_area, !(l.range.height() == 1 && l.range.width() > 1));
                    return Ev::V(match gridcraft_functions::lookup_vec_pos(&v0, &keys_val, len) {
                        Ok(pos) => {
                            let target = if r.range.height() == 1 {
                                (pos < r.range.width() as usize).then(|| CellRef::new(r.range.start.row, r.range.start.col + pos as u32))
                            } else if r.range.width() == 1 || r.range.height() as usize >= key_len {
                                (pos < r.range.height() as usize).then(|| CellRef::new(r.range.start.row + pos as u32, r.range.start.col))
                            } else {
                                None
                            };
                            match target {
                                Some(c) => self.cell(r.sheet, c),
                                None => Value::Error(CellError::NA),
                            }
                        }
                        Err(e) => Value::Error(e),
                    });
                }
                return self.builtin_with_pre("LOOKUP", args, vec![(0, Ev::V(v0)), (1, ev1), (2, ev2)]);
            }
            return self.builtin_with_pre("LOOKUP", args, vec![(0, ev0), (1, ev1), (2, ev2)]);
        }
        self.builtin("LOOKUP", args)
    }

    pub(super) fn cell_info(&mut self, args: &[Expr]) -> Ev {
        let kind = match self.arg_val(args, 0).map(|v| v.scalar().to_text()) {
            Some(Ok(t)) => t.to_ascii_lowercase(),
            Some(Err(e)) => return err(e),
            None => return err(CellError::Value),
        };
        // A locale with spellings of its own reads those and not the English ones (French Excel:
        // `CELL("adresse",A1)`), as Excel reads the text in the language of its interface.
        let kind = match gridcraft_core::locale::current().cell_info_names() {
            [] => kind,
            names => match names.iter().find(|(local, _)| *local == kind) {
                Some((_, english)) => (*english).to_string(),
                None => return err(CellError::Value),
            },
        };
        let area = match args.get(1).map(|a| self.eval(a)) {
            Some(Ev::R(a)) => a.first().copied(),
            None => Some(Area { sheet: self.sheet, range: RangeRef::cell(self.at) }),
            _ => return err(CellError::Value),
        };
        let Some(a) = area else { return err(CellError::Ref) };
        let c = a.range.start;
        let wb = self.host.workbook();
        let sheet = wb.sheet(a.sheet);
        match kind.as_str() {
            "address" => Ev::V(Value::text(format!("${}${}", gridcraft_core::col_to_letters(c.col), c.row + 1))),
            "row" => Ev::V(Value::number(c.row as f64 + 1.0)),
            "col" => Ev::V(Value::number(c.col as f64 + 1.0)),
            "contents" => Ev::V(self.cell(a.sheet, c)),
            "type" => {
                let v = self.cell(a.sheet, c);
                Ev::V(Value::text(match v {
                    Value::Empty => "b",
                    Value::Text(_) => "l",
                    _ => "v",
                }))
            }
            "width" => {
                let chars = sheet.map_or(8.43, |s| {
                    if let Some(base) = s.xlsx_base_col_width
                        && s.cols.get(&c.col).is_none_or(|i| !i.hidden && i.size.is_none())
                    {
                        return f64::from(base);
                    }
                    s.geometry.width_chars(f64::from(s.col_width(c.col)))
                });
                Ev::V(Value::number(chars.round()))
            }
            // Excel's `<folder>/[<file>]<sheet>`, which the classic sheet-name formula splits on
            // the `]`. Empty until the workbook has a file of its own, as in Excel (#1489).
            "filename" => Ev::V(Value::text(match &wb.source_path {
                Some(file) => {
                    let name = file.file_name().unwrap_or_default().to_string_lossy();
                    let on = sheet.map_or("", |s| s.name.as_str());
                    file.parent().unwrap_or(std::path::Path::new("")).join(format!("[{name}]{on}")).to_string_lossy().into_owned()
                }
                None => String::new(),
            })),
            "sheetname" => Ev::V(Value::text(sheet.map(|s| s.name.clone()).unwrap_or_default())),
            "protect" => Ev::V(Value::number(if sheet.is_some_and(|s| wb.styles.get(s.style_id(c)).protection.locked) { 1.0 } else { 0.0 })),
            "format" => {
                let code = sheet.map(|s| wb.styles.get(s.style_id(c)).num_fmt.as_str().to_string()).unwrap_or_default();
                Ev::V(Value::text(cell_format_code(&code)))
            }
            "color" | "parentheses" => Ev::V(Value::Number(0.0)),
            "prefix" => {
                use gridcraft_model::HAlign;
                // A label prefix belongs to typed text: a formula's text result has none.
                let typed = sheet
                    .and_then(|s| s.cell(c))
                    .is_some_and(|cell| cell.formula.is_none() && matches!(&cell.value, Value::Text(t) if !t.is_empty()));
                let align = sheet.map(|s| wb.styles.get(s.style_id(c)).align.h);
                let prefix = if typed {
                    match align {
                        Some(HAlign::General | HAlign::Left) => "'",
                        Some(HAlign::Right) => "\"",
                        Some(HAlign::Center) => "^",
                        Some(HAlign::Fill) => "\\",
                        _ => "",
                    }
                } else {
                    ""
                };
                Ev::V(Value::text(prefix))
            }
            _ => err(CellError::Value),
        }
    }

    pub(super) fn subtotal(&mut self, name: &str, args: &[Expr]) -> Ev {
        // SUBTOTAL needs function_num and ref1; AGGREGATE needs function_num, options and ref1.
        let min_args = if name == "AGGREGATE" { 3 } else { 2 };
        if args.len() < min_args {
            return err(CellError::Value);
        }
        let code = match self.arg_num(args, 0, 0.0) {
            Ok(n) => n.trunc() as u32,
            Err(e) => return err(e),
        };
        let (func, options, rest) = if name == "AGGREGATE" {
            let opt = match self.arg_num(args, 1, 0.0) {
                Ok(n) => n.trunc() as u32,
                Err(e) => return err(e),
            };
            (code, opt, &args[2..])
        } else {
            let (f, ignore_hidden) = if code > 100 { (code - 100, true) } else { (code, false) };
            (f, if ignore_hidden { 5 } else { 0 }, &args[1..])
        };
        if !(1..=19).contains(&func) || (name == "SUBTOTAL" && func > 11) {
            return err(CellError::Value);
        }
        let aggregate_array_form = name == "AGGREGATE" && func >= 14;
        let aggregate_reference_form = name == "AGGREGATE" && !aggregate_array_form;
        let skip_hidden = matches!(options, 1 | 3 | 5 | 7);
        // SUBTOTAL leaves out rows a filter hides whatever the function number (Microsoft's
        // SUBTOTAL documentation); 101-111 also leave out rows hidden by hand.
        let skip_filtered = name == "SUBTOTAL";
        let skip_errors = matches!(options, 2 | 3 | 6 | 7);
        // SUBTOTAL always leaves out nested SUBTOTAL/AGGREGATE cells (101-111 too); AGGREGATE does so for options 0-3.
        let skip_nested = name == "SUBTOTAL" || options <= 3;
        let mut values = Vec::new();
        let mut k = None;
        let refs = if aggregate_array_form { &rest[..1] } else { rest };
        if aggregate_array_form {
            k = rest.get(1).map(|e| self.value(e));
        }
        // Every cell visited (even one skipped as hidden, nested or an error) and every value
        // counts against one budget for the whole call. All arguments are evaluated (references
        // stay lazy) and charged before any cell is read: a value stored in XFD1048576 makes
        // `A:XFD` trim to the whole sheet, ~17 billion cells (#2175).
        enum Input {
            Cells(usize, RangeRef),
            Values(Value),
        }
        let mut inputs = Vec::new();
        let mut budget = MAX_CELLS;
        for e in refs {
            let v = if aggregate_array_form
                && skip_errors
                && let Some(v) = self.eval_aggregate_filtered_div(e)
            {
                Ev::V(v)
            } else {
                self.eval(e)
            };
            match v {
                Ev::R(areas) => {
                    for a in areas {
                        let range = self.trim(&a);
                        budget = match budget.checked_sub(range.count()) {
                            Some(left) => left,
                            None => return err(CellError::Num),
                        };
                        inputs.push(Input::Cells(a.sheet, range));
                    }
                }
                // Functions 1–13 accept references and scalars, not array values.
                Ev::V(Value::Array(_)) if aggregate_reference_form => return err(CellError::Value),
                Ev::V(v) => {
                    let n = match &v {
                        Value::Array(a) => u64::try_from(a.data.len()).unwrap_or(u64::MAX),
                        _ => 1,
                    };
                    budget = match budget.checked_sub(n) {
                        Some(left) => left,
                        None => return err(CellError::Num),
                    };
                    inputs.push(Input::Values(v));
                }
                Ev::L(_) => return err(CellError::Value),
            }
        }
        for input in inputs {
            match input {
                Input::Cells(sheet, range) => {
                    for c in range.iter() {
                        let (hidden, nested) = {
                            let wb = self.host.workbook();
                            let s = wb.sheet(sheet);
                            let hidden =
                                s.is_some_and(|s| if skip_hidden { s.is_row_hidden(c.row) } else { skip_filtered && s.is_row_filtered(c.row) });
                            let nested = skip_nested
                                && s.and_then(|s| s.cell(c)).and_then(|cell| cell.formula.as_ref()).is_some_and(|f| {
                                    let u = f.text().to_ascii_uppercase();
                                    u.contains("SUBTOTAL(") || u.contains("AGGREGATE(")
                                });
                            (hidden, nested)
                        };
                        if hidden || nested {
                            continue;
                        }
                        let v = self.host.cell_value(sheet, c);
                        if skip_errors && v.is_error() {
                            continue;
                        }
                        values.push(v);
                    }
                }
                Input::Values(Value::Array(a)) => values.extend(a.data.iter().filter(|v| !(skip_errors && v.is_error())).cloned()),
                Input::Values(v) => values.push(v),
            }
        }
        if let Some(k) = k {
            return Ev::V(gridcraft_functions::aggregate_values_k(func, &values, &k));
        }
        Ev::V(gridcraft_functions::aggregate_values(func, &values))
    }

    /// Evaluates `num / (cond_lhs <cmp> cond_rhs)` inside `AGGREGATE` with `skip_errors` when
    /// `num` and one side of the comparison are single-column or single-row references of identical
    /// shape and the comparison is `FALSE` on `Value::Empty` (so every trailing blank cell beyond
    /// the sheets' used ranges divides by `FALSE` = `0`, producing `#DIV/0!` which `skip_errors`
    /// discards). Only matched positions inside the used range are read from `num`, avoiding
    /// intermediate array allocations and suffix-range cache churn.
    fn eval_aggregate_filtered_div(&mut self, e: &Expr) -> Option<Value> {
        use gridcraft_formula::BinOp;
        let Expr::Binary(BinOp::Div, num_expr, den_expr) = e else { return None };
        let mut inner = den_expr.as_ref();
        while let Expr::Paren(p) = inner {
            inner = p.as_ref();
        }
        let Expr::Binary(cmp_op @ (BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Gt | BinOp::Le | BinOp::Ge), lhs, rhs) = inner else {
            return None;
        };
        let Expr::Ref(num_ref) = num_expr.as_ref() else { return None };
        let num_areas = self.reference_areas(num_ref).ok()?;
        let [num_area] = num_areas.as_slice() else { return None };
        let num_area = *num_area;
        let (nh, nw) = (num_area.range.height(), num_area.range.width());
        // One cell gives the general path a scalar, which `skip_errors` keeps: leave it to that path.
        if (nh > 1 && nw > 1) || (nh == 1 && nw == 1) {
            return None;
        }
        let match_cond = |this: &Self, e: &Expr| -> Option<Area> {
            let Expr::Ref(r) = e else { return None };
            let areas = this.reference_areas(r).ok()?;
            let [a] = areas.as_slice() else { return None };
            ((a.range.height(), a.range.width()) == (nh, nw)).then_some(*a)
        };
        let (cond_area, key_expr, ref_on_left) =
            if let Some(a) = match_cond(self, lhs) { (a, rhs.as_ref(), true) } else { (match_cond(self, rhs)?, lhs.as_ref(), false) };
        let cells = u64::from(nh) * u64::from(nw);
        if cells > MAX_CELLS {
            return Some(Value::Error(CellError::Num));
        }
        let key = self.value(key_expr);
        if matches!(key, Value::Array(_)) {
            return None;
        }
        // The general path gives an array of errors here, which `skip_errors` drops; a lone error
        // would not be dropped.
        let all_failed = |e: CellError| Value::from(Array::column(vec![Value::Error(e)]));
        if let Value::Error(err) = key {
            return Some(all_failed(err));
        }
        let transition = self.transition;
        let eval_cmp = |v: &Value| -> bool {
            let ord = if ref_on_left { operator_compare(v, &key, transition) } else { operator_compare(&key, v, transition) };
            use std::cmp::Ordering::*;
            match cmp_op {
                BinOp::Eq => ord == Equal,
                BinOp::Ne => ord != Equal,
                BinOp::Lt => ord == Less,
                BinOp::Gt => ord == Greater,
                BinOp::Le => ord != Greater,
                BinOp::Ge => ord != Less,
                _ => false,
            }
        };
        // Trailing cells beyond the sheet's used range are Value::Empty. Only trim when Empty
        // fails the comparison (producing 0 in the denominator -> #DIV/0!, skipped by AGGREGATE).
        if eval_cmp(&Value::Empty) {
            return None;
        }
        let vertical = nw == 1;
        let Some(u) = self.host.used_range(cond_area.sheet) else {
            return Some(all_failed(CellError::Div0));
        };
        let cond_max = if vertical {
            if u.end.col < cond_area.range.start.col || u.start.col > cond_area.range.start.col || u.end.row < cond_area.range.start.row {
                return Some(all_failed(CellError::Div0));
            }
            u.end.row.min(cond_area.range.end.row) - cond_area.range.start.row
        } else {
            if u.end.row < cond_area.range.start.row || u.start.row > cond_area.range.start.row || u.end.col < cond_area.range.start.col {
                return Some(all_failed(CellError::Div0));
            }
            u.end.col.min(cond_area.range.end.col) - cond_area.range.start.col
        };
        let len = cond_max + 1;
        let sys = self.host.workbook().date_system;
        // A numeric key on a transition sheet can match Booleans; the numeric index doesn't
        // contain those. Text keys already fell back above on transition sheets (blank equals text).
        if *cmp_op == BinOp::Eq
            && matches!(key, Value::Text(_) | Value::Number(_))
            && !transition
            && u64::from(len) <= MAX_CELLS
            && let (full_range, base_off) = if vertical {
                let r0 = u.start.row.min(cond_area.range.start.row);
                let r1 = u.end.row.min(cond_area.range.end.row);
                (
                    RangeRef::new(CellRef::new(r0, cond_area.range.start.col), CellRef::new(r1, cond_area.range.start.col)),
                    cond_area.range.start.row - r0,
                )
            } else {
                let c0 = u.start.col.min(cond_area.range.start.col);
                let c1 = u.end.col.min(cond_area.range.end.col);
                (
                    RangeRef::new(CellRef::new(cond_area.range.start.row, c0), CellRef::new(cond_area.range.start.row, c1)),
                    cond_area.range.start.col - c0,
                )
            }
            && (64..=MAX_CELLS).contains(&full_range.count())
            && let Some(cond_arr) = self.host.range_array(cond_area.sheet, full_range)
            && let Some(positions) = match &key {
                Value::Text(t) => cond_arr.text_positions(t),
                Value::Number(n) => cond_arr.number_positions(*n),
                _ => None,
            }
        {
            let end_pos = base_off + len;
            let start_idx = positions.partition_point(|&p| p < base_off);
            let end_idx = positions.partition_point(|&p| p < end_pos);
            let slice = &positions[start_idx..end_idx];
            if !self.spend((slice.len() as u64).saturating_add(1)) {
                return Some(Value::Error(CellError::Calc));
            }
            let mut matched = Vec::with_capacity(slice.len());
            for &p in slice {
                let i = p - base_off;
                let nc = if vertical {
                    CellRef::new(num_area.range.start.row + i, num_area.range.start.col)
                } else {
                    CellRef::new(num_area.range.start.row, num_area.range.start.col + i)
                };
                if let Ok(n) = operator_number(&self.host.cell_value(num_area.sheet, nc), sys, transition) {
                    matched.push(Value::number(n));
                }
            }
            return Some(if matched.is_empty() { all_failed(CellError::Div0) } else { Value::from(Array::column(matched)) });
        }
        if !self.spend(u64::from(len) * 2) {
            return Some(Value::Error(CellError::Calc));
        }
        let mut matched = Vec::new();
        for i in 0..len {
            let cc = if vertical {
                CellRef::new(cond_area.range.start.row + i, cond_area.range.start.col)
            } else {
                CellRef::new(cond_area.range.start.row, cond_area.range.start.col + i)
            };
            let cv = self.host.cell_value(cond_area.sheet, cc);
            if cv.is_error() {
                continue;
            }
            if eval_cmp(&cv) {
                let nc = if vertical {
                    CellRef::new(num_area.range.start.row + i, num_area.range.start.col)
                } else {
                    CellRef::new(num_area.range.start.row, num_area.range.start.col + i)
                };
                if let Ok(n) = operator_number(&self.host.cell_value(num_area.sheet, nc), sys, transition) {
                    matched.push(Value::number(n));
                }
            }
        }
        Some(if matched.is_empty() { all_failed(CellError::Div0) } else { Value::from(Array::column(matched)) })
    }
}

fn filter_operand_may_be_volatile(expr: &Expr, env: &[(String, Ev)]) -> bool {
    // The host caches cell values, and LET/LAMBDA bindings are already evaluated.
    let unbound = |name: &str| !env.iter().rev().any(|(bound, _)| gridcraft_formula::same_name(bound, name));
    match expr {
        Expr::Name(name) => return unbound(name),
        Expr::Ref(_) | Expr::Struct(_) | Expr::Number(_) | Expr::Text(_) | Expr::Bool(_) | Expr::Error(_) | Expr::Missing => return false,
        _ => {}
    }
    let mut volatile = false;
    expr.walk(&mut |node| {
        if !volatile {
            volatile = match node {
                Expr::Name(name) => unbound(name),
                Expr::Invoke(..) => true,
                Expr::Call(name, _) => {
                    let builtin = gridcraft_formula::builtin_identity(name);
                    super::call::bound_future_lambda(env, name).is_some()
                        || ["INDIRECT", "OFFSET", "CELL", "INFO"].iter().any(|f| f.eq_ignore_ascii_case(builtin))
                        || match gridcraft_functions::lookup(builtin) {
                            // Database functions can evaluate formulas in their criteria cells.
                            Some(spec) => spec.volatile || spec.category == gridcraft_functions::Category::Database,
                            None => !gridcraft_functions::is_known_function(builtin),
                        }
                }
                _ => false,
            };
        }
    });
    volatile
}

/// Whether INDEX on an array picks a whole row or column of several values at position
/// (`row`, `col`), which the array-of-positions form answers with #CALC!.
fn index_picks_several_values(src: &Ev, row: i64, col: i64, two_args: bool) -> bool {
    let Ev::V(Value::Array(arr)) = src else { return false };
    let (row, col) = if two_args && arr.rows == 1 { (1, row) } else { (row, col) };
    if row < 0 || col < 0 || row as u64 > arr.rows as u64 || col as u64 > arr.cols as u64 {
        return false;
    }
    (row == 0 && arr.rows > 1) || (col == 0 && arr.cols > 1)
}

#[cfg(test)]
mod tests {
    use super::super::Host;
    use super::*;
    use gridcraft_model::Workbook;

    /// A sheet of blanks that counts the blocks it is asked for.
    struct Counting {
        wb: Workbook,
        cells_read: usize,
        random_draws: usize,
    }
    impl Host for Counting {
        fn workbook(&self) -> &Workbook {
            &self.wb
        }
        fn cell_value(&mut self, sheet: usize, c: CellRef) -> Value {
            self.wb.sheet(sheet).map_or(Value::Empty, |s| s.value(c))
        }
        fn now_serial(&self) -> f64 {
            0.0
        }
        fn random(&mut self) -> f64 {
            self.random_draws += 1;
            if self.random_draws == 1 { 0.25 } else { 0.75 }
        }
        fn range_values(&mut self, sheet: usize, range: RangeRef) -> Vec<Value> {
            self.cells_read += range.count() as usize;
            range.iter().map(|c| self.cell_value(sheet, c)).collect()
        }
    }

    fn eval(src: &str) -> (Value, usize) {
        let mut host = Counting { wb: Workbook::default(), cells_read: 0, random_draws: 0 };
        let mut ev = Evaluator::new(&mut host, 0, CellRef::new(0, 0));
        let v = ev.value(&gridcraft_formula::parser::parse(src).unwrap_or_else(|e| panic!("{e}")));
        (v, host.cells_read)
    }

    #[test]
    fn filter_fallback_does_not_reroll_volatile_include_operands() {
        let mut wb = Workbook::new();
        for (name, formula) in [("Coin", "RAND()<0.5"), ("CoinFlip", "LAMBDA(n,RAND()<0.5)")] {
            wb.names.push(gridcraft_model::DefinedName {
                name: name.into(),
                scope: None,
                formula: formula.into(),
                comment: String::new(),
                hidden: false,
                uid: Default::default(),
                legacy_grid: false,
            });
        }
        let mut host = Counting { wb, cells_read: 0, random_draws: 0 };
        // Both fallback sites: an unindexed TRUE key, and a later array/array equality.
        for formula in [
            r#"FILTER(SEQUENCE(64),(SEQUENCE(64)>0)=(RAND()<0.5),"none")"#,
            r#"FILTER(SEQUENCE(64),((SEQUENCE(64)>0)=Coin)*(SEQUENCE(64)=SEQUENCE(64)),"none")"#,
            r#"FILTER(SEQUENCE(64),(SEQUENCE(64)>0)=CoinFlip(0),"none")"#,
            r#"LET(sequence,LAMBDA(n,RAND()<0.5),FILTER(_xlfn.SEQUENCE(64),(_xlfn.SEQUENCE(64)>0)=sequence(0),"none"))"#,
        ] {
            host.random_draws = 0;
            let expr = gridcraft_formula::parse(formula).unwrap();
            let value = Evaluator::new(&mut host, 0, CellRef::new(0, 0)).value(&expr);
            assert!(matches!(&value, Value::Array(a) if a.rows == 64 && a.data.last() == Some(&Value::Number(64.0))), "{formula}: {value:?}");
            assert_eq!(host.random_draws, 1, "{formula}");
        }
    }

    fn all_calc(v: &Value, n: usize) -> bool {
        matches!(v, Value::Array(a) if a.data.len() == n && a.data.iter().all(|x| *x == Value::Error(CellError::Calc)))
    }

    #[test]
    fn index_positions_that_pick_several_cells_are_calc_without_reading_them() {
        // Each zero row position picks the whole of A1:A50000: #CALC!, decided from the shape. It
        // used to read the 50,000 cells once per position before discarding them.
        let (v, read) = eval("=INDEX(A1:A50000,{0,0,0,0},1)");
        assert!(all_calc(&v, 4), "{v:?}");
        assert_eq!(read, 0);
        // The same for an array source: a whole column of a 3x3 array.
        let (v, _) = eval("=INDEX({1,2,3;4,5,6;7,8,9},{0,0},2)");
        assert!(all_calc(&v, 2), "{v:?}");
        // Single cells are still read.
        let (v, _) = eval("=INDEX({1,2,3;4,5,6;7,8,9},{1,3},2)");
        assert!(matches!(&v, Value::Array(a) if a.data == vec![Value::number(2.0), Value::number(8.0)]), "{v:?}");
    }

    #[test]
    fn aggregate_with_skip_errors_trims_bounded_references_past_used_range() {
        let mut wb = Workbook::default();
        let sh = wb.sheet_mut(0).unwrap_or_else(|| panic!("sheet"));
        // Blank compares equal to text in transition mode. A nonzero key excludes the suffix
        // on either sheet and makes the bounded shortcut safe.
        sh.set_value(CellRef::new(1, 0), Value::Number(1.0));
        sh.set_value(CellRef::new(1, 1), Value::Number(10.0));
        sh.set_value(CellRef::new(2, 0), Value::Number(2.0));
        sh.set_value(CellRef::new(2, 1), Value::Number(20.0));
        sh.set_value(CellRef::new(3, 0), Value::Number(1.0));
        sh.set_value(CellRef::new(3, 1), Value::Number(42.0));
        let expr = gridcraft_formula::parser::parse("=AGGREGATE(15,6,B3:$B$100000/(A3:$A$100000=A2),1)").unwrap_or_else(|e| panic!("{e}"));
        for transition in [false, true] {
            wb.sheet_mut(0).unwrap().transition_evaluation = transition;
            let mut host = Counting { wb: wb.clone(), cells_read: 0, random_draws: 0 };
            let mut ev = Evaluator::new(&mut host, 0, CellRef::new(1, 3));
            assert_eq!(ev.value(&expr), Value::Number(42.0));
            assert_eq!(host.cells_read, 0, "transition={transition}");
        }
    }
}
