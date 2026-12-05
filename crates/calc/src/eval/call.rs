use super::array::{Agg, RangeSum, zip2, zip3};
use super::format::same_kind;
use super::special::{ev_shape, linked_parts, resized_sum_range, resizes_sum_range, takes_reference};
use super::{Area, Arg, Array, CellError, Ev, Evaluator, Expr, FnCtx, Lambda, OneCellReading, Pipe, Value, compare, err};
use std::sync::Arc;

impl<'h> Evaluator<'h> {
    /// `IF` with an array condition: element-wise.
    pub(super) fn if_elementwise(&mut self, arr: &Array, args: &[Expr]) -> Ev {
        let t = self.arg_val(args, 1).unwrap_or(Value::Bool(true));
        let f = if args.len() > 2 { self.arg_val(args, 2).unwrap_or(Value::Bool(false)) } else { Value::Bool(false) };
        Ev::V(zip3(arr, &t, &f, |c, t, f| match c.to_bool() {
            Ok(true) => t.clone(),
            Ok(false) => f.clone(),
            Err(e) => Value::Error(e),
        }))
    }

    pub(super) fn call(&mut self, name: &str, args: &[Expr]) -> Ev {
        // An explicitly qualified call (`_xlfn.VSTACK`, which the parser keeps only under a LET
        // or LAMBDA variable of that name) is the built-in: Excel gives 1 for
        // `LET(vstack,LAMBDA(x,5),_xlfn.VSTACK(1))` (Excel for Mac 16.115.2, object-model
        // measurement of a synthetic workbook).
        let qualified = gridcraft_formula::qualified_builtin(name);
        if qualified.is_some_and(|bare| !gridcraft_functions::is_known_function(bare) && !bare.eq_ignore_ascii_case("ANCHORARRAY")) {
            return err(CellError::Name);
        }
        let name = qualified.unwrap_or(name);
        // The parser normally uppercases calls. An already-stored AST can carry old casing.
        let name = if name.bytes().any(|b| b.is_ascii_lowercase()) {
            gridcraft_functions::canonical_function_name(name).filter(|canonical| canonical.eq_ignore_ascii_case(name)).unwrap_or(name)
        } else {
            name
        };
        // A LET or LAMBDA variable holding a LAMBDA comes before a newer (`_xlfn.`) function of
        // its name: Excel gives 5 for `LET(vstack,LAMBDA(x,5),vstack(1))` (Batch 5,
        // `x30-lambda-collisions` A6). Older functions keep the built-in (unmeasured).
        if qualified.is_none()
            && let Some((_, Ev::L(l))) = self.env.iter().rev().find(|(k, _)| gridcraft_formula::same_name(k, name))
            && gridcraft_formula::file_prefix(name).is_some()
        {
            let l = Arc::clone(l);
            return self.apply_lambda(&l, args);
        }
        match name {
            "IF" => self.if_call(args),
            "IFS" => {
                if args.len() < 2 || !args.len().is_multiple_of(2) {
                    return err(CellError::Value);
                }
                for pair in args.chunks(2) {
                    let [c, v] = pair else { break };
                    let cv = self.value(c);
                    match cv.scalar().to_bool() {
                        Ok(true) => return self.eval(v),
                        Ok(false) => {}
                        Err(e) => return err(e),
                    }
                }
                err(CellError::NA)
            }
            "IFERROR" | "IFNA" => self.if_error_call(name, args),
            "CHOOSE" => self.choose_call(args),
            "SWITCH" => self.switch_call(args),
            "ROW" | "COLUMN" => self.row_column_call(name, args),
            "ROWS" | "COLUMNS" => {
                if args.len() != 1 {
                    return err(CellError::Value);
                }
                let is_rows = name == "ROWS";
                match self.eval(&args[0]) {
                    Ev::R(a) => match a.as_slice() {
                        [a] => Ev::V(Value::number(if is_rows { a.range.height() } else { a.range.width() } as f64)),
                        _ => err(CellError::Ref),
                    },
                    Ev::V(Value::Array(arr)) => Ev::V(Value::number(if is_rows { arr.rows } else { arr.cols } as f64)),
                    Ev::V(Value::Error(e)) => err(e),
                    Ev::V(_) => Ev::V(Value::Number(1.0)),
                    Ev::L(_) => err(CellError::Value),
                }
            }
            "AREAS" => match args.first().map(|a| self.eval(a)) {
                Some(Ev::R(a)) => Ev::V(Value::number(a.len() as f64)),
                Some(Ev::V(Value::Error(e))) => err(e),
                _ => err(CellError::Value),
            },
            "ISREF" => Ev::V(Value::Bool(matches!(args.first().map(|a| self.eval(a)), Some(Ev::R(_))))),
            "ISFORMULA" | "FORMULATEXT" => {
                let Some(Ev::R(a)) = args.first().map(|a| self.eval(a)) else { return err(CellError::NA) };
                let Some(a) = a.first() else { return err(CellError::NA) };
                let wb = self.host.workbook();
                let f = wb.sheet(a.sheet).and_then(|s| s.cell(a.range.start)).and_then(|c| c.formula.as_deref());
                // A formula formatted Hidden on a protected sheet stays hidden from FORMULATEXT too.
                let hidden = wb.sheet(a.sheet).is_some_and(|s| s.is_protected() && wb.styles.get(s.style_id(a.range.start)).protection.hidden);
                if name == "ISFORMULA" {
                    Ev::V(Value::Bool(f.is_some()))
                } else {
                    match f {
                        Some(f) if !hidden => Ev::V(Value::text(format!("={}", f.bar_body()))),
                        _ => err(CellError::NA),
                    }
                }
            }
            "SHEET" | "SHEETS" => self.sheet_call(name, args),
            "OFFSET" => self.offset(args),
            // Non-cell `#` operands stay ANCHORARRAY calls in the tree. Unqualified lexical
            // LAMBDAs have already taken precedence, as for other future functions.
            "ANCHORARRAY" => match args {
                [anchor] => self.unary(gridcraft_formula::UnOp::Spill, anchor),
                _ => err(CellError::Name),
            },
            "INDIRECT" => self.indirect(args),
            "INDEX" => self.index(args),
            "FILTER" => self.filter_call(args),
            "SUMPRODUCT" => self.sumproduct_call(args),
            "XLOOKUP" => self.xlookup(args),
            "VLOOKUP" | "HLOOKUP" => self.vh_lookup(name == "VLOOKUP", args),
            "LOOKUP" => self.lookup_call(args),
            "CELL" => self.cell_info(args),
            "TRIMRANGE" => self.trimrange(args),
            "GETPIVOTDATA" => self.getpivotdata(args),
            "SUBTOTAL" | "AGGREGATE" => self.subtotal(name, args),
            "TEXT" => {
                if args.len() != 2 {
                    return err(CellError::Value);
                }
                let v = self.arg_val(args, 0).unwrap_or_default();
                let f = self.arg_val(args, 1).unwrap_or_default();
                let sys = self.host.workbook().date_system;
                let one = |v: &Value, f: &Value| -> Value {
                    if let Value::Error(e) = v {
                        return Value::Error(*e);
                    }
                    let code = match f.to_text() {
                        Ok(c) => c,
                        Err(e) => return Value::Error(e),
                    };
                    match gridcraft_numfmt::text_function(v, &code, sys) {
                        Ok(s) => Value::text(s),
                        Err(e) => Value::Error(e),
                    }
                };
                Ev::V(zip2(&v, &f, one))
            }
            "LET" => self.let_(args),
            "LAMBDA" => {
                if args.is_empty() {
                    return err(CellError::Value);
                }
                let mut params = Vec::with_capacity(args.len() - 1);
                let mut required = 0;
                for p in &args[..args.len() - 1] {
                    let Expr::Name(n) = p else { return err(CellError::Value) };
                    if let Some(optional) = gridcraft_formula::optional_lambda_parameter(n) {
                        params.push(optional.to_string());
                    } else {
                        params.push(n.trim_start_matches('[').trim_end_matches(']').to_string());
                        required = params.len();
                    }
                }
                let Some(body) = args.last() else { return err(CellError::Value) };
                Ev::L(Arc::new(Lambda { params, required, body: body.clone(), env: self.env.clone(), shift: self.shift }))
            }
            "ISOMITTED" => {
                let r = matches!(args.first(), Some(Expr::Name(n)) if self.env.iter().rev().find(|(k, _)| gridcraft_formula::same_name(k, n)).is_some_and(|(_, v)| matches!(v, Ev::V(Value::Empty))));
                Ev::V(Value::Bool(r))
            }
            "MAP" | "REDUCE" | "SCAN" | "BYROW" | "BYCOL" | "MAKEARRAY" => self.higher_order(name, args),
            "GROUPBY" | "PIVOTBY" => {
                // The aggregation may be a function given by name (`SUM`): pass it as its name.
                let i = if name == "GROUPBY" { 2 } else { 3 };
                match args.get(i).and_then(|a| self.function_by_name(a)) {
                    Some(f) => {
                        let mut args = args.to_vec();
                        if let Some(a) = args.get_mut(i) {
                            *a = Expr::Text(f.into());
                        }
                        self.builtin(name, &args)
                    }
                    None => self.builtin(name, args),
                }
            }
            "NOW" | "TODAY" | "RAND" | "RANDBETWEEN" | "RANDARRAY" => {
                self.host.note_volatile();
                self.builtin(name, args)
            }
            _ => self.builtin(name, args),
        }
    }

    fn if_call(&mut self, args: &[Expr]) -> Ev {
        if args.is_empty() || args.len() > 3 {
            return err(CellError::Value);
        }
        let condition = self.arg_val(args, 0).unwrap_or_default();
        if let Value::Array(array) = &condition {
            let when_true = self.arg_val(args, 1).unwrap_or(Value::Bool(true));
            let when_false = if args.len() > 2 { self.arg_val(args, 2).unwrap_or(Value::Bool(false)) } else { Value::Bool(false) };
            let deref_empty = |v: &Value| if matches!(v, Value::Empty) { Value::Number(0.0) } else { v.clone() };
            return Ev::V(zip3(array, &when_true, &when_false, |condition, when_true, when_false| match condition.to_bool() {
                Ok(true) => deref_empty(when_true),
                Ok(false) => deref_empty(when_false),
                Err(error) => Value::Error(error),
            }));
        }
        match condition.to_bool() {
            Ok(true) => match args.get(1) {
                Some(Expr::Missing) => Ev::V(Value::Number(0.0)),
                Some(expression) => self.eval(expression),
                None => Ev::V(Value::Bool(true)),
            },
            Ok(false) => match args.get(2) {
                Some(Expr::Missing) => Ev::V(Value::Number(0.0)),
                Some(expression) => self.eval(expression),
                None => Ev::V(Value::Bool(false)),
            },
            Err(error) => err(error),
        }
    }

    fn if_error_call(&mut self, name: &str, args: &[Expr]) -> Ev {
        if args.len() != 2 {
            return err(CellError::Value);
        }
        let value = self.arg_ev(args, 0).unwrap_or(Ev::V(Value::Empty));
        let na_only = name == "IFNA";
        let catches = |error: CellError| !na_only || error == CellError::NA;
        match &value {
            Ev::V(Value::Error(error)) if catches(*error) => self.eval(&args[1]),
            Ev::V(Value::Array(array)) if array.data.iter().any(|item| item.as_error().is_some_and(catches)) => {
                let alternate = self.arg_val(args, 1).unwrap_or_default();
                Ev::V(replace_errors(array, &alternate, catches))
            }
            Ev::R(_) => self.if_error_reference(value.clone(), args, catches),
            _ => value,
        }
    }

    fn if_error_reference(&mut self, value: Ev, args: &[Expr], catches: impl Fn(CellError) -> bool + Copy) -> Ev {
        match self.deref(value.clone()) {
            Value::Error(error) if catches(error) => self.eval(&args[1]),
            Value::Array(ref array) if array.data.iter().any(|item| item.as_error().is_some_and(catches)) => {
                let alternate = self.arg_val(args, 1).unwrap_or_default();
                Ev::V(replace_errors(array, &alternate, catches))
            }
            _ => value,
        }
    }
}

/// IFERROR's (IFNA's) result over an array: each error it catches gives way to the alternate's
/// value at the same position, an array alternate broadcast over the array as an operator's
/// operands are (Excel's cached result in a public test workbook: `{=IFERROR(G5:G8/0,F5:F8)}`
/// over four rows shows F5, F6, F7 and F8).
fn replace_errors(array: &Array, alternate: &Value, catches: impl Fn(CellError) -> bool) -> Value {
    let cols = array.cols.max(1);
    let data = array
        .data
        .iter()
        .enumerate()
        .map(|(i, item)| match item.as_error() {
            Some(e) if catches(e) => match alternate {
                Value::Array(a) => a.get_broadcast(i / cols, i % cols),
                v => v.clone(),
            },
            _ => item.clone(),
        })
        .collect();
    Array::new(array.rows, array.cols, data).map(Value::from).unwrap_or(Value::Error(CellError::Value))
}

impl Evaluator<'_> {
    fn choose_call(&mut self, args: &[Expr]) -> Ev {
        if args.len() < 2 {
            return err(CellError::Value);
        }
        let index = self.value(&args[0]);
        if let Value::Array(_) = index {
            let Some(spec) = gridcraft_functions::lookup("CHOOSE") else { return err(CellError::Name) };
            let mut evaluated = vec![Arg::val(index)];
            for argument in &args[1..] {
                evaluated.push(Arg::val(self.value(argument)));
            }
            let mut context = FnCtx { ev: self, criteria: None, lambda: None };
            return gridcraft_functions::call(spec, &evaluated, &mut context).pipe(Ev::V);
        }
        let index = match index.to_number() {
            Ok(number) => number.trunc() as i64,
            Err(error) => return err(error),
        };
        if index < 1 || index as usize >= args.len() {
            return err(CellError::Value);
        }
        self.eval(&args[index as usize])
    }

    fn switch_call(&mut self, args: &[Expr]) -> Ev {
        if args.len() < 3 {
            return err(CellError::Value);
        }
        let value = self.arg_val(args, 0).unwrap_or_default().scalar();
        if let Value::Error(error) = value {
            return err(error);
        }
        let choices = &args[1..];
        for pair in choices.as_chunks::<2>().0 {
            let (candidate, result) = (&pair[0], &pair[1]);
            let candidate = self.value(candidate).scalar();
            if !candidate.is_error() && compare(&value, &candidate) == std::cmp::Ordering::Equal && same_kind(&value, &candidate) {
                return self.eval(result);
            }
        }
        if let Some(default) = choices.get(choices.len().saturating_sub(1)).filter(|_| choices.len() % 2 == 1) {
            self.eval(default)
        } else {
            err(CellError::NA)
        }
    }

    fn row_column_call(&mut self, name: &str, args: &[Expr]) -> Ev {
        let is_row = name == "ROW";
        if args.is_empty() || matches!(args.first(), Some(Expr::Missing)) {
            return Ev::V(Value::number(if is_row { self.at.row + 1 } else { self.at.col + 1 } as f64));
        }
        let areas = match self.eval(&args[0]) {
            Ev::R(areas) => areas,
            Ev::V(Value::Error(error)) => return err(error),
            // An array of values (not a reference) gives an array of the same shape: each error
            // passes through and every other value is #VALUE! (Excel's cached results in a public
            // test workbook: `MATCH(3,ERROR.TYPE(COLUMN(IF(A3:C3<>"~N/A",A3:C3))),0)` with
            // A3:C3 holding #N/A, a number and #N/A is 2).
            Ev::V(Value::Array(array)) => {
                let data = array.data.iter().map(|v| Value::Error(v.as_error().unwrap_or(CellError::Value))).collect();
                return Ev::V(Array::new(array.rows, array.cols, data).map(Value::from).unwrap_or(Value::Error(CellError::Value)));
            }
            _ => return err(CellError::Value),
        };
        let Some(area) = areas.first() else { return err(CellError::Ref) };
        let range = self.trim_lines(area, is_row);
        if is_row {
            let values: Vec<Value> = (range.start.row..=range.end.row).map(|row| Value::number(row as f64 + 1.0)).collect();
            if values.len() == 1 { Ev::V(values.into_iter().next().unwrap_or_default()) } else { Ev::V(Array::column(values).into()) }
        } else {
            let values: Vec<Value> = (range.start.col..=range.end.col).map(|col| Value::number(col as f64 + 1.0)).collect();
            if values.len() == 1 { Ev::V(values.into_iter().next().unwrap_or_default()) } else { Ev::V(Array::row(values).into()) }
        }
    }

    fn sheet_call(&mut self, name: &str, args: &[Expr]) -> Ev {
        let is_sheet = name == "SHEET";
        if args.is_empty() {
            let count = if is_sheet { self.sheet + 1 } else { self.host.workbook().sheets.len() };
            return Ev::V(Value::number(count as f64));
        }
        match self.eval(&args[0]) {
            Ev::R(areas) if is_sheet => match areas.first() {
                // A sheet of a linked workbook has no number in this one.
                Some(area) if linked_parts(area.sheet).is_some() => err(CellError::NA),
                Some(area) => Ev::V(Value::number(area.sheet as f64 + 1.0)),
                None => err(CellError::Ref),
            },
            Ev::R(areas) => {
                let mut sheets: Vec<usize> = areas.iter().map(|area| area.sheet).collect();
                sheets.dedup();
                Ev::V(Value::number(sheets.len() as f64))
            }
            Ev::V(Value::Text(name)) if is_sheet => {
                self.host.workbook().sheet_index(&name).map_or(err(CellError::NA), |index| Ev::V(Value::number(index as f64 + 1.0)))
            }
            // An error argument is returned as it is (Excel's cached result in a public test
            // workbook: `SHEET(1/0)` is #DIV/0!).
            Ev::V(Value::Error(e)) if is_sheet => err(e),
            _ => err(CellError::NA),
        }
    }

    pub(super) fn builtin(&mut self, name: &str, args: &[Expr]) -> Ev {
        self.builtin_with_pre(name, args, Vec::new())
    }

    pub(super) fn builtin_with_pre(&mut self, name: &str, args: &[Expr], mut pre: Vec<(usize, Ev)>) -> Ev {
        let Some(spec) = gridcraft_functions::lookup(name) else {
            // A defined name holding a LAMBDA, or a LET-bound lambda. `_xludf.` names a workbook
            // name, never a variable or a built-in.
            let callee = match gridcraft_formula::user_defined_name(name) {
                Some(defined) => Some(self.defined_name(defined)),
                // Future built-ins without an implementation cannot call defined names.
                None if gridcraft_formula::file_prefix(name).is_some() => self.local_name(name),
                None => Some(self.name(name)),
            };
            return match callee {
                Some(Ev::L(l)) => self.apply_lambda(&l, args),
                Some(Ev::V(Value::Error(x))) => err(x),
                _ => err(CellError::Name),
            };
        };
        if args.len() < spec.min_args || args.len() > spec.max_args {
            return err(CellError::Value);
        }
        if let Some(kind) = Agg::of(spec.name) {
            return self.aggregate(kind, args);
        }
        let mut evaluated = Vec::with_capacity(args.len());
        // SUMIF/AVERAGEIF: the size of the criteria range (argument 1), which the sum range takes.
        let mut criteria_shape = None;
        // Database functions: the criteria range (argument 2), whose formulas are computed criteria.
        let mut criteria = None;
        // GROUPBY/PIVOTBY: the LAMBDA given as their function.
        let mut lambda = None;
        let lambda_at = match name {
            "GROUPBY" => Some(2),
            "PIVOTBY" => Some(3),
            _ => None,
        };
        for (i, a) in args.iter().enumerate() {
            let mut ev = match pre.iter().position(|(idx, _)| *idx == i) {
                Some(p) => pre.swap_remove(p).1,
                None => self.eval(a),
            };
            if lambda_at == Some(i)
                && let Ev::L(l) = &ev
            {
                lambda = Some(l.clone());
                ev = Ev::V(Value::Empty);
            }
            if spec.category == gridcraft_functions::Category::Database
                && i == 2
                && let Ev::R(areas) = &ev
                && let [area] = areas.as_slice()
            {
                criteria = Some(*area);
            }
            // Range parameters of the *IF(S) family take only references, and not references into
            // a linked workbook: Excel answers `#VALUE!` (or the cell's error) while the source
            // workbook is closed. A written error (`#REF!` left by a deleted range, here or in a
            // linked workbook: `[1]Data!#REF!`) is that error, and so is an error computed where
            // the reference should be (`COUNTIF(INDIRECT("bad"),…)` is `#REF!`, not a count over
            // a one-cell range holding the error).
            let linked = matches!(&ev, Ev::R(areas) if areas.iter().any(|x| linked_parts(x.sheet).is_some()));
            if takes_reference(spec.name, i)
                && (linked || matches!(ev, Ev::V(Value::Error(_))) || matches!(a, Expr::Error(_) | Expr::LinkedRefError(_)))
            {
                return err(match self.deref(ev) {
                    Value::Error(e) => e,
                    _ => CellError::Value,
                });
            }
            if resizes_sum_range(name, args.len()) {
                if i == 0 {
                    criteria_shape = ev_shape(&ev);
                } else if i == 2
                    && let (Some((h, w)), Ev::R(areas)) = (criteria_shape, &ev)
                    && let [area] = areas.as_slice()
                {
                    ev = Ev::R(vec![Area { sheet: area.sheet, range: resized_sum_range(area.range, h, w) }]);
                }
            }
            let from_ref = matches!(ev, Ev::R(_));
            let written_shape = match &ev {
                Ev::R(areas) => match areas.as_slice() {
                    [area] => Some((area.range.height() as usize, area.range.width() as usize)),
                    _ => None,
                },
                _ => None,
            };
            // A legacy lookup's multi-area index is an invalid reference, not a vector of
            // indexes. Keep it reference-sourced so a miss still beats the index error.
            let legacy_lookup_index = self.legacy_array && i == 2 && matches!(spec.name, "VLOOKUP" | "HLOOKUP");
            let value = match ev {
                Ev::R(areas) if areas.len() > 1 && !legacy_lookup_index => {
                    // Multi-area references (unions): flatten into one row for aggregates.
                    let mut vals = Vec::new();
                    for ar in &areas {
                        match self.area_value(ar) {
                            Value::Array(a) => vals.extend(a.data.iter().cloned()),
                            v => vals.push(v),
                        }
                    }
                    Value::from(Array::row(vals))
                }
                ev => self.deref(ev),
            };
            // A large reference is read inside the used range only (`A:A`): its full shape goes
            // with it, for functions that count the blanks past it (COUNTIF, COUNTBLANK).
            let full_shape = match (&value, written_shape) {
                (Value::Array(a), Some(shape)) if (a.rows, a.cols) != shape => Some(shape),
                _ => None,
            };
            // Only an argument left out (`f(a,,b)`) is omitted; one that computes a blank is given.
            let blank_value = !from_ref && value == Value::Empty && lambda_at != Some(i) && !matches!(a, Expr::Missing);
            let value = one_cell_reference_as_array(self.host.one_cell_reading(), spec.name, from_ref, value);
            evaluated.push(Arg { value, from_ref, blank_value, full_shape });
        }
        // The function may go through every value it is given (a SUM inside each call of a
        // LAMBDA over a large array): the values count against the cell's work.
        let values = evaluated.iter().fold(0u64, |n, a| n.saturating_add(if let Value::Array(x) = &a.value { x.data.len() as u64 } else { 1 }));
        if !self.spend(values) {
            return err(CellError::Calc);
        }
        let database = criteria.is_some();
        let mut ctx = FnCtx { ev: self, criteria, lambda };
        let v = gridcraft_functions::call(spec, &evaluated, &mut ctx);
        // A computed criterion that ran out of work counted as not met: the result leaves
        // records out.
        if database && self.exhausted {
            return err(CellError::Calc);
        }
        Ev::V(v)
    }

    /// Performs aggregation operations without copying its ranges: blocks are folded over the stored
    /// cells, so no array is built and there is no `MAX_CELLS` limit. Arguments are evaluated and read one
    /// after another, as the array path does, so volatile formulas (like `RAND`) see the same order.
    /// Only `SUM`, `COUNT` and `AVG` are supported currently.
    fn aggregate(&mut self, kind: Agg, args: &[Expr]) -> Ev {
        let mut acc = RangeSum::default();
        let mut direct_error = None;
        let mut first_error = None;
        for a in args {
            // An omitted argument is a 0 that counts (see AVERAGE in gridcraft-functions).
            let mut ev = if kind == Agg::Average && matches!(a, Expr::Missing) { Ev::V(Value::Number(0.0)) } else { self.eval(a) };
            // A literal text argument contributes zero on transition sheets.
            if self.transition && kind == Agg::Average && matches!(ev, Ev::V(Value::Text(_))) {
                let mut literal = a;
                while let Expr::Paren(inner) = literal {
                    literal = inner;
                }
                if matches!(literal, Expr::Text(_)) {
                    ev = Ev::V(Value::Number(0.0));
                }
            }
            let steps = match ev {
                Ev::R(areas) => areas.iter().map(|area| self.aggregate_area(kind, area, &mut acc)).collect(),
                Ev::V(Value::Error(e)) => {
                    if kind != Agg::Count && direct_error.is_none() {
                        direct_error = Some(e);
                    }
                    vec![self.aggregate_value(kind, Value::Error(e), false, &mut acc)]
                }
                ev => {
                    let value = self.deref(ev);
                    vec![self.aggregate_value(kind, value, false, &mut acc)]
                }
            };
            if first_error.is_none() {
                first_error = steps.into_iter().find_map(Result::err);
            }
        }
        direct_error.map(err).or(first_error).unwrap_or_else(|| Ev::V(acc.finish(kind)))
    }

    /// Adds one area to `acc`; `Err` is the result the function ends with.
    fn aggregate_area(&mut self, kind: Agg, a: &Area, acc: &mut RangeSum) -> Result<(), Ev> {
        if !a.range.is_single() && linked_parts(a.sheet).is_none() {
            // Adding the block's remembered sum to anything but +0.0 would add in another order.
            // COUNT never reads the sum, so it may reuse every block.
            if (kind == Agg::Count || acc.sum.to_bits() == 0)
                && let Some(mut block) = self.host.range_sum(a.sheet, a.range)
            {
                if block.count != 0 {
                    block.count = block.count.saturating_add(acc.count);
                    *acc = block;
                }
                return Ok(());
            }
            // Folded without building an array, but still walked: the part inside the used
            // range counts against the cell's work.
            let r = self.read_range(a);
            if !self.spend(u64::from(r.height()) * u64::from(r.width())) {
                return Err(err(CellError::Calc));
            }
            let mut error = None;
            let walked = self.host.visit_range(a.sheet, a.range, &mut |v| match acc.add_cell(kind, v) {
                Ok(()) => true,
                Err(e) => {
                    error = Some(e);
                    false
                }
            });
            if walked {
                return error.map_or(Ok(()), |e| Err(err(e)));
            }
        }
        let value = self.area_value(a);
        self.aggregate_value(kind, value, true, acc)
    }

    /// SUM folds each numeric value into the running total. AVERAGE and COUNT keep using the
    /// worksheet functions for argument coercion and their existing per-argument grouping.
    fn aggregate_value(&mut self, kind: Agg, value: Value, from_ref: bool, acc: &mut RangeSum) -> Result<(), Ev> {
        if !from_ref && !self.spend_on(&value) {
            return Err(err(CellError::Calc));
        }
        if kind == Agg::Sum {
            match value {
                Value::Array(a) => a.iter().try_for_each(|v| acc.add_cell(kind, v)).map_err(err)?,
                Value::Error(e) => return Err(err(e)),
                Value::Number(n) => acc.push(n),
                Value::Empty => (),
                _ if from_ref => (),
                v => acc.push(v.to_number().map_err(err)?),
            }
            return Ok(());
        }
        let (Some(sum), Some(count)) = (gridcraft_functions::lookup("SUM"), gridcraft_functions::lookup("COUNT")) else {
            return Err(err(CellError::Name));
        };
        let args = [Arg { value, from_ref, blank_value: false, full_shape: None }];
        if kind != Agg::Count {
            match gridcraft_functions::call(sum, &args, &mut FnCtx { ev: self, criteria: None, lambda: None }) {
                Value::Number(n) => acc.sum += n,
                other => return Err(Ev::V(other)),
            }
        }
        match gridcraft_functions::call(count, &args, &mut FnCtx { ev: self, criteria: None, lambda: None }) {
            Value::Number(n) => acc.count = acc.count.saturating_add(n as u64),
            other => return Err(Ev::V(other)),
        }
        Ok(())
    }

    /// A worksheet function given by name where a function is expected (`BYROW(A1:C3,SUM)`,
    /// `GROUPBY(A2:A9,B2:B9,SUM)`): its name, unless a LET/LAMBDA variable or a defined name has
    /// that name.
    pub(super) fn function_by_name(&self, e: &Expr) -> Option<String> {
        let Expr::Name(n) = e else { return None };
        if self.env.iter().any(|(k, _)| gridcraft_formula::same_name(k, n)) || self.host.workbook().name(n, self.sheet).is_some() {
            return None;
        }
        let u = n.to_ascii_uppercase();
        gridcraft_functions::lookup(&u).map(|_| u)
    }
}

/// SUMPRODUCT reads a reference as an array even when it is one cell, so text there counts as 0,
/// whether it is written with two corners or one: Excel 16.114 calculates `SUMPRODUCT(A1,B1)`
/// and `SUMPRODUCT(A1:A1,B1:B1)` over the text "4" (typed or a formula's) and 2 as 0. A value
/// written in the formula is left as it is. Excel 2013 and earlier ([`OneCellReading::Scalar`])
/// read a reference to one cell as the value in it, text included.
fn one_cell_reference_as_array(reading: OneCellReading, function: &str, from_ref: bool, value: Value) -> Value {
    if reading == OneCellReading::Array && function == "SUMPRODUCT" && from_ref && !matches!(value, Value::Array(_)) {
        Value::from(Array::scalar(value))
    } else {
        value
    }
}
