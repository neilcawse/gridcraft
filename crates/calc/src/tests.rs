use gridcraft_core::{CellError, CellRef, Value};
use gridcraft_model::{Cell, Formula, Workbook};

use crate::Calc;

fn c(s: &str) -> CellRef {
    CellRef::parse(s).unwrap()
}

struct T {
    wb: Workbook,
    calc: Calc,
}

impl T {
    fn new() -> T {
        T { wb: Workbook::new(), calc: Calc::new() }
    }
    fn set(&mut self, at: &str, input: &str) {
        let cell = if input.starts_with('=') {
            Cell::formula(Formula::new(input))
        } else {
            Cell::value(gridcraft_core::parse::parse_input(input, self.wb.date_system).value)
        };
        self.wb.sheet_mut(0).unwrap().cells.set(c(at), cell);
        self.calc.cells_changed(&mut self.wb, &[(0, c(at))]);
    }
    fn set_legacy_array(&mut self, at: &str, input: &str, range: &str) {
        let mut formula = Formula::new(input);
        formula.array = gridcraft_core::RangeRef::parse(range);
        assert!(formula.array.is_some(), "{range}");
        std::sync::Arc::make_mut(&mut self.wb.sheets[0]).cells.set(c(at), Cell::formula(formula));
        self.calc.cells_changed(&mut self.wb, &[(0, c(at))]);
    }
    fn get(&self, at: &str) -> Value {
        self.wb.sheet(0).unwrap().value(c(at))
    }
    fn num(&self, at: &str) -> f64 {
        self.get(at).as_f64().unwrap_or_else(|| panic!("{at} = {:?}", self.get(at)))
    }
}

#[test]
fn near_zero_at_the_end_of_an_arithmetic_formula() {
    let mut t = T::new();
    // Microsoft's documented example of cancellation in a final addition/subtraction.
    t.set("A1", "=1.333+1.225-1.333-1.225");
    t.set("A2", "=(1.333+1.225-1.333-1.225)*1E16");
    t.set("A3", "=1E-15-0");
    assert_eq!(t.num("A1"), 0.0);
    assert_ne!(t.num("A2"), 0.0);
    assert_eq!(t.num("A3"), 1e-15);
}

#[test]
fn power_operator_and_function_share_odd_reciprocal_exponents() {
    let mut t = T::new();
    // Excel's cached result in a public test workbook is approximately -2 for POWER(-8, 1/3) and (-8)^(1/3).
    for (exp, result) in [("1/3", Some(-2.0)), ("1/5", Some(-8.0_f64.powf(0.2))), ("2/3", None), ("1/2", None), ("0.3333333333333334", None)] {
        t.set("A1", &format!("=(-8)^({exp})"));
        t.set("A2", &format!("=POWER(-8,{exp})"));
        assert_eq!(t.get("A1"), t.get("A2"));
        if let Some(expected) = result {
            assert!((t.num("A1") - expected).abs() < 1e-14, "{exp}");
        } else {
            assert_eq!(t.get("A1"), Value::Error(CellError::Num), "{exp}");
        }
    }
}

#[test]
fn unary_plus_preserves_values_but_not_reference_identity() {
    let mut t = T::new();
    t.set("A1", "TRUE");
    t.set("B1", "=+TRUE");
    t.set("B2", "=+A1");
    t.set("B3", "=TYPE(+\"3\")");
    t.set("B4", "=IF(+A2=\"\",\"\",+A2)");
    t.set("B5", "=+A2");
    t.set("B6", "=+A1+1");
    t.set("B7", "=-A1");
    t.set("B8", "=+{TRUE;\"3\";#N/A}");
    t.set("B11", "=ISREF(+A1)");

    assert_eq!(t.get("B1"), Value::Bool(true));
    assert_eq!(t.get("B2"), Value::Bool(true));
    assert_eq!(t.num("B3"), 2.0);
    assert_eq!(t.get("B4"), Value::text(""));
    assert_eq!((t.num("B5"), t.num("B6"), t.num("B7")), (0.0, 2.0, -1.0));
    assert_eq!(t.get("B8"), Value::Bool(true));
    assert_eq!(t.get("B9"), Value::text("3"));
    assert_eq!(t.get("B10"), Value::Error(CellError::NA));
    assert_eq!(t.get("B11"), Value::Bool(false));
}

#[test]
fn transition_arithmetic_uses_the_formula_worksheet() {
    let mut t = T::new();
    t.wb.sheets.push(std::sync::Arc::new(gridcraft_model::Sheet::new("Ordinary")));
    t.wb.sheet_mut(0).unwrap().transition_evaluation = true;
    t.wb.sheet_mut(1).unwrap().cells.set(c("A1"), Cell::value(Value::text("text")));
    t.wb.sheet_mut(1).unwrap().cells.set(c("B1"), Cell::formula(Formula::new("=Sheet1!A1+2")));
    t.wb.sheet_mut(1).unwrap().cells.set(c("C1"), Cell::formula(Formula::new("=ROUND(SUM(Sheet1!B1:C1),2)")));
    t.set("A1", "text");
    t.set("B1", "=4+(Ordinary!A1-2)/2");
    t.set("C1", "=SUM({\"-\",2}+1)");
    t.set("D1", "=7+\"comment\"/2");
    t.set("E1", "=1/A1");
    t.set("F1", "=A1&#N/A");
    t.set("G1", "=A1&\"!\"");
    t.set("H1", "=2+-A1");
    t.calc.recalc_all(&mut t.wb);

    assert_eq!((t.num("B1"), t.num("C1"), t.num("D1"), t.num("H1")), (3.0, 4.0, 7.0, 2.0));
    assert_eq!(t.get("E1"), Value::Error(CellError::Div0));
    assert_eq!(t.get("F1"), Value::Error(CellError::NA));
    assert_eq!(t.get("G1"), Value::text("text!"));
    assert_eq!(t.wb.sheet(1).unwrap().value(c("B1")), Value::Error(CellError::Value));
    assert_eq!(t.wb.sheet(1).unwrap().value(c("C1")), Value::number(7.0));
}

#[test]
fn transition_comparisons_coerce_blank_and_empty_text() {
    for transition in [false, true] {
        let mut t = T::new();
        t.wb.sheet_mut(0).unwrap().transition_evaluation = transition;
        t.set("A2", "=\"\"");
        t.set("B1", "=IF(A1=\" \",12.5,0)");
        t.set("B2", "=IF(0=A2,\"\",4)");
        t.set("B3", "=\"abc\"=0");
        t.set("B4", "=\"\"=\" \"");
        t.set("B5", "=A1=#N/A");
        assert_eq!(t.num("B1"), if transition { 12.5 } else { 0.0 });
        assert_eq!(t.get("B2"), if transition { Value::text("") } else { Value::number(4.0) });
        assert_eq!(t.get("B3"), Value::Bool(transition));
        assert_eq!(t.get("B4"), Value::Bool(false));
        assert_eq!(t.get("B5"), Value::Error(CellError::NA));
    }
}

fn set_transition(t: &mut T, enabled: bool) {
    if let Some(sheet) = t.wb.sheet_mut(0) {
        sheet.transition_evaluation = enabled;
    }
}

#[test]
fn measured_transition_comparisons() {
    for transition in [false, true] {
        let mut t = T::new();
        set_transition(&mut t, transition);
        t.set("A2", "=\"\"");
        t.set("A3", "text");
        t.set("A4", "=\"1\"");
        t.set("A5", "FALSE");
        t.set("A6", "TRUE");
        for (formula, ordinary, lotus) in [
            ("=A1=A3", false, true),
            ("=A4=A1", false, true),
            ("=A3<>0", true, false),
            ("=0<>A4", true, false),
            ("=\" \"<1", false, true),
            ("=A4>1", true, false),
            ("=A5<=\"1\"", false, true),
            ("=1>=A6", false, true),
            ("=A5=A2", false, true),
            ("=A2=0", false, true),
            ("=A3=A4", false, false),
            ("=A2<A4", true, true),
        ] {
            t.set("B1", formula);
            assert_eq!(t.get("B1"), Value::Bool(if transition { lotus } else { ordinary }), "{formula}");
        }
    }
}

#[test]
fn measured_transition_concat_blank() {
    for transition in [false, true] {
        let mut t = T::new();
        set_transition(&mut t, transition);
        t.set("A2", "=\"\"");
        let blank = if transition { Value::Error(CellError::Value) } else { Value::text("x") };
        for (formula, expected) in [
            ("=\"x\"&A1", blank.clone()),
            ("=IF(A1=\"\",\"x\"&A1,\"no\")", blank),
            ("=A1&A1", if transition { Value::Error(CellError::Value) } else { Value::text("") }),
            ("=1&A1", if transition { Value::Error(CellError::Value) } else { Value::text("1") }),
            ("=\"\"&A1", if transition { Value::Error(CellError::Value) } else { Value::text("") }),
            ("=A1&\"\"", if transition { Value::Error(CellError::Value) } else { Value::text("") }),
            ("=INDEX(A1:A2,1)&\"x\"", if transition { Value::Error(CellError::Value) } else { Value::text("x") }),
            ("=IF(TRUE,A1)&\"x\"", if transition { Value::Error(CellError::Value) } else { Value::text("x") }),
            // Not measured: empty text keeps the previous result.
            ("=\"x\"&A2", Value::text("x")),
            ("=\"x\"&#N/A", Value::Error(CellError::NA)),
        ] {
            t.set("B1", formula);
            assert_eq!(t.get("B1"), expected, "{formula}");
        }
        t.set("B3", "=A1:A2&\"x\"");
        assert_eq!(t.get("B3"), if transition { Value::Error(CellError::Value) } else { Value::text("x") });
        assert_eq!(t.get("B4"), Value::text("x"));
    }
}

#[test]
fn measured_transition_average_text_literal() {
    for transition in [false, true] {
        let mut t = T::new();
        set_transition(&mut t, transition);
        t.set("A1", "-1");
        t.set("A2", "=\"1\"");
        t.set("A3", "text");
        t.set("B1", "=AVERAGE(A1:A3)");
        t.set("B2", "=AVERAGE(-1,\"1\")");
        t.set("B3", "=AVERAGE(-1,\"abc\")");
        t.set("B4", "=AVERAGE(-1,\"\")");
        t.set("B5", "=AVERAGE(-1,A2)");
        t.set("B6", "=AVERAGE(-1,A4)");
        t.set("B7", "=AVERAGE(-1,TRUE)");
        assert_eq!(t.get("B1"), Value::number(-1.0));
        assert_eq!(t.get("B2"), Value::number(if transition { -0.5 } else { 0.0 }));
        let expected = if transition { Value::number(-0.5) } else { Value::Error(CellError::Value) };
        assert_eq!([t.get("B3"), t.get("B4")], [expected.clone(), expected]);
        assert_eq!([t.num("B5"), t.num("B6"), t.num("B7")], [-1.0, -1.0, 0.0]);
    }
}

#[test]
fn measured_transition_database_plain_text_criterion() {
    for transition in [false, true] {
        let mut t = T::new();
        set_transition(&mut t, transition);
        for (at, input) in
            [("A1", "Color"), ("A2", "Blue"), ("A3", "Bluebird"), ("A4", "Bluesky"), ("A5", "DarkBlue"), ("B1", "Color"), ("B2", "Blue")]
        {
            t.set(at, input);
        }
        t.set("C1", "=DCOUNTA(A1:A5,1,B1:B2)");
        assert_eq!(t.get("C1"), Value::number(if transition { 1.0 } else { 3.0 }));
        t.set("B2", "Blue*");
        assert_eq!(t.get("C1"), Value::number(3.0));
    }
}

#[test]
fn measured_transition_datevalue_non_text() {
    for transition in [false, true] {
        let mut t = T::new();
        set_transition(&mut t, transition);
        t.set("A1", "=\"08/14 \"");
        t.set("B1", "=DATEVALUE(A1+1)");
        t.set("B2", "=DATEVALUE(A1)");
        t.set("B3", "=DATEVALUE(A1)+1");
        t.set("A3", "5");
        assert_eq!(t.get("B1"), if transition { Value::number(1.0) } else { Value::Error(CellError::Value) });
        assert!(t.num("B2") > 0.0);
        assert_eq!(t.num("B3"), t.num("B2") + 1.0);
        for (formula, value) in [
            ("=DATEVALUE(1)", 1.0),
            ("=DATEVALUE(0)", 0.0),
            ("=DATEVALUE(1.5)", 1.5),
            ("=DATEVALUE(-5)", -5.0),
            ("=DATEVALUE(TRUE)", 1.0),
            ("=DATEVALUE(A2)", 0.0),
            ("=DATEVALUE(A3)", 5.0),
            ("=DATEVALUE(A1-1)", -1.0),
            ("=DATEVALUE(A1*1)", 0.0),
            ("=DATEVALUE(2958466)", 2_958_466.0),
            ("=DATEVALUE(1E9)", 1e9),
        ] {
            t.set("B4", formula);
            assert_eq!(t.get("B4"), if transition { Value::number(value) } else { Value::Error(CellError::Value) }, "{formula}");
        }
        t.set("B4", "=DATEVALUE(A1&\"\")");
        assert_eq!(t.get("B4"), t.get("B2"));
        t.set("B4", "=DATEVALUE(\"5\")");
        assert_eq!(t.get("B4"), Value::Error(CellError::Value));
    }
}

#[test]
fn measured_aggregate_reference_form_rejects_computed_arrays() {
    for transition in [false, true] {
        let mut t = T::new();
        set_transition(&mut t, transition);
        for (at, input) in [("A1", "-1"), ("A2", "=\"1\""), ("A3", "a"), ("B1", "y"), ("B2", "n"), ("B3", "y")] {
            t.set(at, input);
        }
        t.set("C1", "=AGGREGATE(2,6,A1:A3/(B1:B3=\"y\"))");
        t.set("C2", "=AGGREGATE(2,6,(A1:A3+0)/(B1:B3=\"y\"))");
        t.set("C3", "=AGGREGATE(2,6,A1:A3)");
        t.set("C4", "=AGGREGATE(2,6,-1)");
        assert_eq!([t.get("C1"), t.get("C2")], [Value::Error(CellError::Value), Value::Error(CellError::Value)]);
        assert_eq!([t.get("C3"), t.get("C4")], [Value::number(1.0), Value::number(1.0)]);
    }
}

#[test]
fn measured_aggregate_reference_form_rejects_array_constants() {
    for transition in [false, true] {
        let mut t = T::new();
        set_transition(&mut t, transition);
        for (name, formula) in [("ArrConst", "={1,2,3}"), ("ArrExpr", "={1,2}*1")] {
            t.wb.names.push(gridcraft_model::DefinedName {
                name: name.into(),
                scope: None,
                formula: formula.into(),
                comment: String::new(),
                hidden: false,
                uid: Default::default(),
                legacy_grid: false,
            });
        }
        for (at, input) in [("A1", "1"), ("A2", "2"), ("A3", "3")] {
            t.set(at, input);
        }
        for code in 1..=13 {
            t.set("B1", &format!("=AGGREGATE({code},6,{{1,2,3}})"));
            assert_eq!(t.get("B1"), Value::Error(CellError::Value), "code={code}, transition={transition}");
        }
        for formula in [
            "=AGGREGATE(9,6,ArrConst)",
            "=AGGREGATE(9,6,A1:A3,{1,2})",
            "=AGGREGATE(9,6,ArrExpr)",
            "=AGGREGATE(9,6,LET(x,{1,2,3},x))",
            "=AGGREGATE(9,6,(A1:A3)*1)",
        ] {
            t.set("B1", formula);
            assert_eq!(t.get("B1"), Value::Error(CellError::Value), "{formula}");
        }
        t.set("B1", "=AGGREGATE(14,6,{1,2,3},1)");
        assert_eq!(t.get("B1"), Value::number(3.0));
    }
}

#[test]
fn measured_multisheet_reference_in_arithmetic_and_sum() {
    for transition in [false, true] {
        let mut t = T::new();
        set_transition(&mut t, transition);
        for (name, value) in [("First", 2.0), ("Last", 3.0)] {
            let mut sheet = gridcraft_model::Sheet::new(name);
            sheet.set_value(c("A1"), Value::number(value));
            t.wb.sheets.push(std::sync::Arc::new(sheet));
        }
        t.set("A1", "=First:Last!A1+0");
        // The legacy workbook importer inserts implicit intersection in scalar context.
        t.set("A3", "=@First:Last!A1+0");
        t.set("A2", "=SUM(First:Last!A1)");
        assert_eq!(t.get("A1"), Value::Error(CellError::Ref));
        assert_eq!(t.get("A3"), Value::Error(CellError::Ref));
        assert_eq!(t.get("A2"), Value::number(5.0));
    }
}

#[test]
fn transition_arithmetic_in_a_sheet_scoped_name_follows_the_formula_worksheet() {
    let mut t = T::new();
    t.wb.sheets.push(std::sync::Arc::new(gridcraft_model::Sheet::new("Ordinary")));
    t.wb.sheet_mut(0).unwrap().transition_evaluation = true;
    for (name, scope) in [("Flagged", Some(0)), ("Plain", Some(1)), ("Book", None)] {
        t.wb.names.push(gridcraft_model::DefinedName {
            name: name.into(),
            scope,
            formula: "\"text\"+2".into(),
            comment: String::new(),
            hidden: false,
            uid: Default::default(),
            legacy_grid: false,
        });
    }
    let ordinary = t.wb.sheet_mut(1).unwrap();
    ordinary.cells.set(c("A1"), Cell::formula(Formula::new("=Sheet1!Flagged")));
    ordinary.cells.set(c("A2"), Cell::formula(Formula::new("=Plain")));
    ordinary.cells.set(c("A3"), Cell::formula(Formula::new("=Book")));
    t.set("A1", "=Flagged");
    t.set("A2", "=Ordinary!Plain");
    t.set("A3", "=Book");
    t.calc.recalc_all(&mut t.wb);

    // The worksheet holding the formula decides, not the sheet the name is scoped to.
    assert_eq!((t.num("A1"), t.num("A2"), t.num("A3")), (2.0, 2.0, 2.0));
    for at in ["A1", "A2", "A3"] {
        assert_eq!(t.wb.sheet(1).unwrap().value(c(at)), Value::Error(CellError::Value), "Ordinary!{at}");
    }
}

#[test]
fn transition_arithmetic_applies_to_aggregate_filtered_division() {
    let mut t = T::new();
    t.wb.sheet_mut(0).unwrap().transition_evaluation = true;
    for (at, input) in [("A1", "5"), ("A2", "text"), ("A3", "7"), ("B1", "y"), ("B2", "y"), ("B3", "y")] {
        t.set(at, input);
    }
    t.set("C1", "=AGGREGATE(15,6,A1:A3/(B1:B3=\"y\"),1)");
    // Text divided by TRUE contributes a zero to SMALL on the transition sheet.
    assert_eq!(t.get("C1"), Value::number(0.0));

    // Trailing blanks match zero too, so this case must evaluate the full range.
    t.set("B1", "=\"\"");
    t.set("B2", "0");
    t.set("C2", "=AGGREGATE(14,6,A1:A64/(B1:B64=0),63)");
    assert_eq!(t.get("C2"), Value::number(0.0));
}

#[test]
fn transition_aggregate_filtered_division_matches_boolean_to_number() {
    let mut t = T::new();
    set_transition(&mut t, true);
    for (at, input) in [("A1", "5"), ("B1", "1"), ("A65", "7"), ("B65", "TRUE")] {
        t.set(at, input);
    }
    // Both fast calls must run in one pass to share the cached column and warm its index.
    if let Some(sheet) = t.wb.sheet_mut(0) {
        for (at, formula) in [
            ("C1", "=AGGREGATE(14,6,A1:A100/(B1:B100=1),1)"),
            ("C2", "=AGGREGATE(14,6,(A1:A100/(B1:B100=1))*1,1)"),
            ("C3", "=AGGREGATE(14,6,A1:A100/(B1:B100=1),2)"),
        ] {
            sheet.cells.set(c(at), Cell::formula(Formula::new(formula)));
        }
    }
    t.calc.recalc_all(&mut t.wb);
    assert_eq!([t.get("C1"), t.get("C2")], [Value::number(7.0), Value::number(7.0)]);
    assert_eq!(t.get("C3"), Value::number(5.0));
}

/// The AGGREGATE filtered-division shortcut gives what the general path gives (the same formula
/// wrapped in `*1`, which the shortcut does not take), on ordinary and transition sheets: text,
/// errors, blanks, empty text and spaces on both sides, trailing blanks past the used range,
/// predicates that match nothing, and an error key.
#[test]
fn aggregate_filtered_division_shortcut_matches_the_general_path() {
    for transition in [false, true] {
        let mut t = T::new();
        t.wb.sheet_mut(0).unwrap().transition_evaluation = transition;
        let nums = ["5", "text", "=1/0", "TRUE", "", "=\"\"", "3", "=\"4\"", "2"];
        let conds = ["y", " ", "", "=\"\"", "0", "=1/0", "Y", "=\" \"", "1", "FALSE"];
        for r in 1..=70 {
            for (col, input) in [("A", nums[r % nums.len()]), ("B", conds[r * 7 / 3 % conds.len()])] {
                if !input.is_empty() {
                    t.set(&format!("{col}{r}"), input);
                }
            }
        }
        let mut mismatches = Vec::new();
        let mut row = 1;
        for key in ["\"y\"", "\" \"", "\"\"", "0", "1", "FALSE", "#N/A"] {
            for op in ["=", "<>", "<", ">", "<=", ">="] {
                for end in [3, 70, 100] {
                    let body = format!("A1:A{end}/(B1:B{end}{op}{key})");
                    t.set(&format!("D{row}"), &format!("=AGGREGATE(14,6,{body},1)"));
                    t.set(&format!("E{row}"), &format!("=AGGREGATE(14,6,({body})*1,1)"));
                    let (fast, general) = (t.get(&format!("D{row}")), t.get(&format!("E{row}")));
                    if fast != general {
                        mismatches.push(format!("AGGREGATE(14,6,{body},1): {fast:?} vs {general:?}"));
                    }
                    row += 1;
                }
            }
        }
        assert!(mismatches.is_empty(), "transition={transition}: {mismatches:#?}");
    }
}

#[test]
fn spill_range_operator() {
    let mut t = T::new();
    t.set("A1", "3");
    t.set("B1", "=SEQUENCE(A1)");
    t.set("C1", "=SUM(B1#)");
    t.set("C2", "=ROWS(B1#)");
    assert_eq!((t.num("C1"), t.num("C2")), (6.0, 3.0));
    // Growing and shrinking the spill recalculates its users.
    t.set("A1", "5");
    assert_eq!((t.num("C1"), t.num("C2")), (15.0, 5.0));
    t.set("A1", "2");
    assert_eq!((t.num("C1"), t.num("C2")), (3.0, 2.0));
    // A blocked spill, or a cell that doesn't spill, gives #REF!.
    t.set("B2", "x");
    assert_eq!(t.get("C1"), Value::Error(CellError::Ref));
    t.set("B2", "");
    assert_eq!(t.num("C1"), 3.0);
    t.set("D1", "=SUM(A1#)");
    assert_eq!(t.get("D1"), Value::Error(CellError::Ref));
    // Through a defined name.
    t.wb.names.push(gridcraft_model::DefinedName {
        name: "Seq".into(),
        scope: None,
        formula: "Sheet1!$B$1#".into(),
        comment: String::new(),
        hidden: false,
        uid: Default::default(),
        legacy_grid: false,
    });
    t.set("E1", "=SUM(Seq)*10");
    assert_eq!(t.num("E1"), 30.0);
    t.set("A1", "4");
    assert_eq!(t.num("E1"), 100.0);
}

/// `#` after a function returning a reference is the spill of the cell it refers to; files spell
/// it `_xlfn.ANCHORARRAY(OFFSET(…))`. Excel's cached results in a public test workbook.
#[test]
fn spill_of_a_returned_reference() {
    let mut t = T::new();
    t.set("A1", "3");
    t.set("B1", "=SEQUENCE(A1)");
    t.set("C1", "=SUM(_xlfn.ANCHORARRAY(OFFSET(A1,0,1)))");
    t.set("C2", "=SUM(_xlfn.ANCHORARRAY(OFFSET(A1,0,0)))");
    t.set("C3", "=LET(anchorarray,LAMBDA(x,5),ANCHORARRAY(B1))");
    t.set("C4", "=LET(anchorarray,LAMBDA(x,5),SUM(OFFSET(A1,0,1)#))");
    t.set("C5", "=LET(anchorarray,LAMBDA(x,5),LAMBDA(ANCHORARRAY(B1))())");
    assert_eq!(t.num("C1"), 6.0);
    assert_eq!(t.get("C2"), Value::Error(CellError::Ref));
    assert_eq!((t.num("C3"), t.num("C4"), t.num("C5")), (5.0, 6.0, 5.0));
}

/// Excel's cached results in a public test workbook: `SHEET` returns an error argument, and
/// `COLUMN` of one whole row runs to the sheet's edge; reading the row's values also keeps its
/// full width, so that both sides of `(7:7<>"")*COLUMN(7:7)` line up.
#[test]
fn sheet_error_and_whole_row_columns() {
    let mut t = T::new();
    t.set("B7", "x");
    t.set("A1", "=SHEET(1/0)");
    t.set("A2", "=MAX(COLUMN(7:7))");
    t.set("A4", "=MAX((7:7<>\"\")*COLUMN(7:7))");
    assert_eq!(t.get("A1"), Value::Error(CellError::Div0));
    assert_eq!(t.num("A2"), 16384.0);
    assert_eq!(t.num("A4"), 2.0);
}

/// Excel's cached results in public test workbooks: whole rows that end short of the sheet's
/// bottom keep their height past the data (`ROW($1:$175)` lines up with `$B$2:$B$176`), and ROW
/// or COLUMN of an array of values passes each error through and is #VALUE! elsewhere.
#[test]
fn bounded_whole_rows_and_row_column_of_values() {
    let mut t = T::new();
    t.set("B2", "x");
    t.set("D1", "=ROWS(ROW($1:$175))");
    t.set("D2", "=ROWS($2:$176)");
    t.set("D3", "=SUM(--(($B$2:$B$176=\"x\")*ROW($1:$175)>0))");
    t.set("A10", "=NA()");
    t.set("B10", "5");
    t.set("C10", "=NA()");
    t.set("D10", "=MATCH(3,ERROR.TYPE(COLUMN(IF(A10:C10<>\"~N/A\",A10:C10))),0)");
    t.set("D11", "=ERROR.TYPE(ROW({1,2}))");
    assert_eq!((t.num("D1"), t.num("D2"), t.num("D3")), (175.0, 175.0, 1.0));
    assert_eq!(t.num("D10"), 2.0);
    assert_eq!(t.num("D11"), 3.0);
}

#[test]
fn whole_column_coordinate_and_value_reads_keep_distinct_shapes() {
    let mut t = T::new();
    t.set("A11", "1");
    t.set("D1", "=ROWS(A:C+0)");
    t.set("D2", "=COLUMNS(A:C+0)");
    t.set("D3", "=COLUMNS(COLUMN(A:C))");
    assert_eq!((t.num("D1"), t.num("D2"), t.num("D3")), (11.0, 3.0, 3.0));
    for spill in ["A1", "A4"] {
        let mut t = T::new();
        t.set(spill, "=SEQUENCE(4200)");
        t.set("D1", "1");
        t.set("E2", "=MAX(ROW(D:D))");
        t.set("F2", "=COLUMNS(D:IZ+0)");
        t.set("G2", "=ROWS(D:IZ+0)");
        t.set("B2", "=ROWS(ROW(200:374))");
        t.set("C2", "=COLUMNS(COLUMN(D:IZ))");
        t.calc.recalc_all(&mut t.wb);
        assert_eq!((t.num("B2"), t.num("C2"), t.num("F2")), (175.0, 257.0, 4.0), "spill at {spill}");
        assert_eq!(t.num("E2"), t.num("G2"), "spill at {spill}");
    }
}

#[test]
fn bang_reference_in_a_local_name_uses_the_formula_sheet() {
    use gridcraft_model::{DefinedName, Sheet};
    let mut t = T::new();
    t.wb.sheets.push(std::sync::Arc::new(Sheet::new("Other")));
    t.wb.names.push(DefinedName {
        name: "LocalValue".into(),
        scope: Some(1),
        formula: "!$A$1+Other!$A$2".into(),
        comment: String::new(),
        hidden: false,
        uid: Default::default(),
        legacy_grid: false,
    });
    t.wb.sheet_mut(1).unwrap().cells.set(c("A1"), Cell::value(Value::Number(99.0)));
    t.wb.sheet_mut(1).unwrap().cells.set(c("A2"), Cell::value(Value::Number(1.0)));
    t.set("A1", "10");
    t.set("B1", "=Other!LocalValue");
    assert_eq!(t.num("B1"), 11.0);
    t.set("A1", "20");
    assert_eq!(t.num("B1"), 21.0);
}

#[test]
fn iferror_and_ifna_replace_corresponding_array_members() {
    let mut t = T::new();
    t.set("A1", "=NA()");
    t.set("A2", "=1/0");
    t.set("C1", "=IFERROR(A1:A2,{10;20})");
    t.set("D1", "=IFERROR({#N/A;#DIV/0!},{30;40})");
    t.set("E1", "=IFNA({#N/A;#N/A;#DIV/0!},{50;60;70})");
    assert_eq!((t.num("C1"), t.num("C2"), t.num("D1"), t.num("D2"), t.num("E1"), t.num("E2")), (10.0, 20.0, 30.0, 40.0, 50.0, 60.0));
    assert_eq!(t.get("E3"), Value::Error(CellError::Div0));
}

#[test]
fn measured_excel_scalar_and_coordinate_results() {
    let mut t = T::new();
    t.set("A1", "=AVERAGE(4,2,)");
    t.set("A2", "=IFERROR(ERROR.TYPE(HYPERLINK(NA(),\"Click\")),0)");
    t.set("A3", "=IFERROR(ERROR.TYPE(IRR({-1,#REF!,2})),0)");
    t.set("A4", "=IFERROR(ERROR.TYPE(COLUMN(IF({TRUE,TRUE},{#N/A,2}))),0)");
    assert_eq!((t.num("A1"), t.num("A2"), t.num("A3"), t.num("A4"), t.num("B4")), (2.0, 7.0, 3.0, 7.0, 3.0));
}

/// Excel's cached result in a public test workbook: `AVERAGE(F2,…,F11,)` over eight cells is
/// their sum divided by nine, on the folded path too.
#[test]
fn average_counts_an_omitted_argument() {
    let mut t = T::new();
    t.set("A1", "4");
    t.set("A2", "2");
    t.set("B1", "=AVERAGE(A1,A2,)");
    t.set("B2", "=AVERAGE(A1:A2,)");
    assert_eq!((t.num("B1"), t.num("B2")), (2.0, 2.0));
}

#[test]
fn arrays_that_spill_as_before_do_not_requeue_their_dependents() {
    // Two arrays that each read the other's spill area, and a formula reading both spills.
    let mut t = T::new();
    t.set("A1", "=SEQUENCE(2)+0*B2");
    t.set("B1", "=SEQUENCE(2)+0*A2");
    t.set("C1", "=SUM(A1#)+SUM(B1#)");
    // An edit that spills the same values again: one round, not one per round up to the limit.
    t.set("A1", "=SEQUENCE(2)+0*B2+0");
    assert_eq!((t.num("A2"), t.num("B2"), t.num("C1")), (2.0, 2.0, 6.0));
    assert!(t.calc.last_recalc_cells <= 3, "{} formulas evaluated for one edit", t.calc.last_recalc_cells);
    // Only the anchor's value changes: formulas reading the whole spill still see it.
    t.set("A1", "={7;2}+0*B2");
    assert_eq!((t.num("A1"), t.num("C1")), (7.0, 12.0));
    // A spill that does change still reaches its dependents.
    t.set("A1", "=SEQUENCE(2)*10+0*B2");
    assert_eq!((t.num("A2"), t.num("C1")), (20.0, 33.0));
}

#[test]
fn arithmetic_and_dependencies() {
    let mut t = T::new();
    t.set("A1", "2");
    t.set("A2", "3");
    t.set("A3", "=A1*A2+1");
    assert_eq!(t.num("A3"), 7.0);
    t.set("A1", "10");
    assert_eq!(t.num("A3"), 31.0);
    t.set("B1", "=SUM(A1:A3)");
    assert_eq!(t.num("B1"), 44.0);
    t.set("A2", "0");
    assert_eq!(t.num("A3"), 1.0);
    assert_eq!(t.num("B1"), 11.0);
}

#[test]
fn chains_out_of_order() {
    let mut t = T::new();
    t.set("A5", "=A4+1");
    t.set("A4", "=A3+1");
    t.set("A3", "=A2+1");
    t.set("A2", "=A1+1");
    t.set("A1", "1");
    assert_eq!(t.num("A5"), 5.0);
}

#[test]
fn references_into_linked_workbooks_read_the_saved_values() {
    use gridcraft_model::{ExternalBook, ExternalName, ExternalSheet};
    let mut t = T::new();
    let prices = ExternalSheet {
        name: "P&L Prices".into(),
        cells: vec![(c("A1"), Value::text("gas")), (c("B1"), Value::Number(4.5)), (c("A2"), Value::text("power")), (c("B2"), Value::Number(61.0))],
        ..Default::default()
    };
    let rates = ExternalSheet { name: "Rates".into(), cells: vec![(c("C3"), Value::Number(2.0))], ..Default::default() };
    let failed = ExternalSheet { name: "Failed".into(), cells: vec![(c("A1"), Value::Number(9.0))], refresh_error: true, ..Default::default() };
    let unreadable = ExternalSheet { name: "Unreadable".into(), refresh_error: true, ..Default::default() };
    let names = vec![
        ExternalName { name: "Gas".into(), sheet: None, refers_to: "'P&L Prices'!$B$1".into() },
        ExternalName { name: "Rate".into(), sheet: Some(1), refers_to: "$C$3".into() },
        // Names inside a linked name are the linked workbook's too.
        ExternalName { name: "GasTwice".into(), sheet: None, refers_to: "Gas*2".into() },
        ExternalName { name: "RatePlus".into(), sheet: Some(1), refers_to: "Rate+GasTwice".into() },
        // A sheet range or a sheetless reference in a workbook-level name can't be resolved
        // from the saved values (and must not read this workbook's cells).
        ExternalName { name: "Span".into(), sheet: None, refers_to: "Rates:Failed!$A$1".into() },
        ExternalName { name: "Loose".into(), sheet: None, refers_to: "$E$9".into() },
    ];
    t.wb.external_books =
        vec![ExternalBook::default(), ExternalBook { sheets: vec![prices, rates, failed, unreadable], names, ..Default::default() }].into();
    t.wb.names.push(gridcraft_model::DefinedName {
        name: "Price".into(),
        scope: None,
        formula: "'[2]P&L Prices'!$A$1:$B$65536".into(),
        comment: String::new(),
        hidden: false,
        uid: Default::default(),
        legacy_grid: false,
    });
    t.set("A1", "='[2]P&L Prices'!B2*2");
    t.set("A2", "=VLOOKUP(\"gas\",Price,2,FALSE)");
    t.set("A3", "=SUM('[2]P&L Prices'!B1:B9)+[2]Rates!C3");
    t.set("A4", "=[2]Rates!A1");
    assert_eq!((t.num("A1"), t.num("A2"), t.num("A3"), t.num("A4")), (122.0, 4.5, 67.5, 0.0));
    // A sheet the link didn't save, or a book that isn't linked, is #REF! as before.
    t.set("A5", "=[2]Other!A1");
    t.set("A6", "=[1]Rates!C3");
    t.set("A7", "='[3]Rates'!C3");
    for at in ["A5", "A6", "A7"] {
        assert_eq!(t.get(at), Value::Error(CellError::Ref), "{at}");
    }
    // A sheet whose last refresh failed keeps its saved cells; anything else in it is #REF!.
    t.set("A8", "=[2]Failed!A1+[2]Failed!B1");
    t.set("A9", "=[2]Failed!A1");
    t.set("A10", "=SUM([2]Failed!A1:B1)");
    assert_eq!((t.get("A8"), t.num("A9"), t.get("A10")), (Value::Error(CellError::Ref), 9.0, Value::Error(CellError::Ref)));
    // A reference Excel found deleted in a linked workbook is #REF!.
    t.set("A14", "=[2]Rates!#REF!+1");
    assert_eq!(t.get("A14"), Value::Error(CellError::Ref));
    // A whole column, or more columns than a block can hold, reaches the same uncached cells, and
    // every cell of a failed sheet that saved none is #REF!.
    t.set("A11", "=SUM([2]Failed!A:A)");
    t.set("A12", "=SUM([2]Failed!A1:A2)");
    t.set("A13", "=SUM([2]Failed!A:Z)");
    t.set("A15", "=[2]Unreadable!C3");
    for at in ["A11", "A12", "A13", "A15"] {
        assert_eq!(t.get(at), Value::Error(CellError::Ref), "{at}");
    }
    // The linked workbook's own names: workbook-scoped and sheet-scoped.
    t.set("B1", "=[2]!Gas*10");
    t.set("B2", "=[2]Rates!Rate+1");
    assert_eq!((t.num("B1"), t.num("B2")), (45.0, 3.0));
    t.set("B3", "=[2]!Missing");
    assert_eq!(t.get("B3"), Value::Error(CellError::Ref));
    t.set("E9", "100");
    t.set("B4", "=[2]!GasTwice");
    t.set("B5", "=[2]Rates!RatePlus");
    t.set("B6", "=[2]!Span");
    t.set("B7", "=[2]!Loose");
    assert_eq!((t.num("B4"), t.num("B5")), (9.0, 11.0));
    assert_eq!((t.get("B6"), t.get("B7")), (Value::Error(CellError::Ref), Value::Error(CellError::Ref)));
    // SUMIF and friends need references; Excel can't read a closed workbook through them.
    t.set("C1", "=SUMIF('[2]P&L Prices'!A1:A2,\"gas\",'[2]P&L Prices'!B1:B2)");
    t.set("C2", "=COUNTIF(#REF!,\">0\")");
    t.set("C3", "=SUMIF(Price,\"gas\")");
    assert_eq!(
        (t.get("C1"), t.get("C2"), t.get("C3")),
        (Value::Error(CellError::Value), Value::Error(CellError::Ref), Value::Error(CellError::Value))
    );
    // Linked sheets print as Excel writes them: quoted only when the sheet name needs it.
    let f = t.wb.sheet(0).unwrap().cells.get(c("A3")).and_then(|x| x.formula.clone()).unwrap();
    assert_eq!(gridcraft_formula::print(&f.expr().unwrap()), "SUM('[2]P&L Prices'!B1:B9)+[2]Rates!C3");
}

#[test]
fn external_names_resolve_on_sheets_with_literal_exclamation_marks() {
    use gridcraft_model::{ExternalBook, ExternalName, ExternalSheet};
    let mut t = T::new();
    let sheet = ExternalSheet {
        name: "A!B's".into(),
        cells: vec![(c("A1"), Value::Number(4.0)), (c("X1"), Value::Number(3.0)), (c("A2"), Value::Number(9.0))],
        ..Default::default()
    };
    let names = vec![
        ExternalName { name: "Rates".into(), sheet: Some(0), refers_to: "$A$1:$A$2".into() },
        ExternalName { name: "Rates".into(), sheet: None, refers_to: "'A!B''s'!$X$1".into() },
        ExternalName { name: "Alias".into(), sheet: None, refers_to: "'A!B''s'!Rates".into() },
    ];
    t.wb.external_books = vec![ExternalBook { sheets: vec![sheet], names, ..Default::default() }].into();
    for (at, text, value) in [
        ("B1", "='[1]A!B''s'!X1", 3.0),
        ("B2", "=@'[1]A!B''s'!Rates", 9.0),
        ("C2", "=[1]!Rates", 3.0),
        ("D2", "=SUMPRODUCT(SQRT('[1]A!B''s'!Rates))", 5.0),
        ("E2", "=SUM([1]!Alias)", 13.0),
    ] {
        t.set(at, text);
        assert_eq!(t.get(at), Value::Number(value), "{text}");
    }
    // An index too large for any link names no linked workbook, like `[2]` here.
    for (at, text) in [("F2", "=[2]!Rates"), ("G2", "=[18446744073709551616]!Rates")] {
        t.set(at, text);
        assert_eq!(t.get(at), Value::Error(CellError::Ref), "{text}");
    }
}

#[test]
fn linked_names_that_cannot_be_calculated_keep_their_saved_value() {
    use gridcraft_model::{ExternalBook, ExternalName, ExternalSheet};
    let mut t = T::new();
    let data = ExternalSheet { name: "Data".into(), cells: vec![(c("A1"), Value::Number(7.0))], ..Default::default() };
    let failed = ExternalSheet { name: "Failed".into(), cells: vec![], refresh_error: true, ..Default::default() };
    let name = |name: &str, refers_to: &str| ExternalName { name: name.into(), sheet: None, refers_to: refers_to.into() };
    let names = vec![
        name("Broken", "#REF!"),
        // Saved without a definition.
        name("Blank", ""),
        name("Span", "Data:Failed!$A$1"),
        name("Loose", "$E$9"),
        name("Elsewhere", "Gone!$A$1"),
        name("Inner", "Undefined*2"),
        name("Good", "Data!$A$1"),
    ];
    t.wb.external_books = vec![ExternalBook { sheets: vec![data, failed], names, ..Default::default() }].into();
    // Cells as read from a file: the formula and the value Excel saved for it.
    let saved = [
        ("B1", "=[1]!Broken", Value::Number(20.0)),
        ("B2", "=[1]!Blank", Value::text("KW")),
        ("B3", "=[1]!Span", Value::Number(3.0)),
        ("B4", "=[1]!Loose", Value::Number(4.0)),
        ("B5", "=[1]!Elsewhere", Value::Number(5.0)),
        ("B6", "=[1]!Inner+1", Value::Number(6.0)),
        ("B7", "=[1]!Good*2", Value::Number(99.0)),
        ("B8", "=[1]!Undefined", Value::Number(8.0)),
        ("B9", "=[1]Failed!B1", Value::Number(9.0)),
        ("B10", "=B1+1", Value::Number(0.0)),
        ("B11", "=[1]!Broken", Value::Empty),
    ];
    for (at, formula, value) in saved {
        let mut cell = Cell::formula(Formula::new(formula));
        cell.value = value;
        t.wb.sheet_mut(0).unwrap().cells.set(c(at), cell);
    }
    t.calc.recalc_all(&mut t.wb);
    let expect = |t: &T| {
        // Linked values only change when the link is updated, so Excel keeps showing these.
        assert_eq!(t.num("B1"), 20.0);
        assert_eq!(t.get("B2"), Value::text("KW"));
        assert_eq!([t.num("B3"), t.num("B4"), t.num("B5"), t.num("B6")], [3.0, 4.0, 5.0, 6.0]);
        // What the saved values can answer is calculated, and users of a kept value see it.
        assert_eq!((t.num("B7"), t.num("B10")), (14.0, 21.0));
        // A name the link doesn't define, a cell of a refresh-error sheet that saved no cells,
        // and a formula with no saved value are still #REF!.
        for at in ["B8", "B9", "B11"] {
            assert_eq!(t.get(at), Value::Error(CellError::Ref), "{at}");
        }
    };
    expect(&t);
    // Recalculating again keeps them.
    t.set("E9", "100");
    t.calc.recalc_all(&mut t.wb);
    expect(&t);
}

/// Excel-cached values in the public fuse corpus file 0003fea7…: `IFERROR(VLOOKUP(…,'[1]PIVOT FOR
/// FTES SUBJECT TOTALS'!$A:M,…),"")` shows 0 where the key's row is saved but the hit cell isn't,
/// on a sheet whose last refresh failed. Converted Enron workbooks show `#REF!` for such cells, so
/// a formula reading one keeps its saved value; one that only reads saved cells is calculated.
#[test]
fn uncached_cells_of_a_failed_linked_sheet_keep_the_saved_formula_value() {
    use gridcraft_model::{ExternalBook, ExternalSheet};
    let mut t = T::new();
    let cells = vec![(c("A1"), Value::text("ACCT")), (c("B1"), Value::Number(16.7)), (c("A2"), Value::text("ADS"))];
    let partial = ExternalSheet { name: "Pivot".into(), cells, refresh_error: true, ..Default::default() };
    t.wb.external_books = vec![ExternalBook { sheets: vec![partial], ..Default::default() }].into();
    let saved = [
        ("B1", "=IFERROR(VLOOKUP(\"ACCT\",[1]Pivot!$A:M,3,FALSE),\"\")", Value::Number(0.0)),
        ("B2", "=[1]Pivot!X338", Value::Number(0.0)),
        ("B3", "=B2+1", Value::Number(1.0)),
        ("B4", "=VLOOKUP(\"ACCT\",[1]Pivot!$A:M,2,FALSE)", Value::Number(3.0)),
        ("B5", "=[1]Pivot!C9", Value::Error(CellError::Ref)),
        ("B6", "=A1+[1]Pivot!X338+[1]Pivot!B1", Value::Number(42.0)),
        ("B7", "=SUM([1]Pivot!A1:C1)", Value::Number(42.0)),
    ];
    for (at, formula, value) in saved {
        let mut cell = Cell::formula(Formula::new(formula));
        cell.value = value;
        t.wb.sheet_mut(0).unwrap().cells.set(c(at), cell);
    }
    t.calc.recalc_all(&mut t.wb);
    assert_eq!((t.num("B1"), t.num("B2"), t.num("B3"), t.num("B4")), (0.0, 0.0, 1.0, 16.7));
    assert_eq!(t.get("B5"), Value::Error(CellError::Ref));
    assert_eq!(t.get("B6"), Value::Number(42.0));
    assert_eq!(t.get("B7"), Value::Error(CellError::Ref));
    t.set("A2", "1");
    assert_eq!(t.get("B6"), Value::Number(42.0));
    t.set("A1", "1");
    assert_eq!(t.get("B6"), Value::Error(CellError::Ref));
    t.calc.recalc_all(&mut t.wb);
    assert_eq!(t.get("B6"), Value::Error(CellError::Ref));
    // Entered again, they are calculated: the uncached cell is #REF!.
    t.set("B1", "=IFERROR(VLOOKUP(\"ACCT\",[1]Pivot!$A:M,3,FALSE),\"\")");
    t.set("B2", "=[1]Pivot!X338");
    assert_eq!((t.get("B1"), t.get("B2"), t.get("B3")), (Value::text(""), Value::Error(CellError::Ref), Value::Error(CellError::Ref)));
}

#[test]
fn linked_dynamic_array_keeps_saved_spill_values_after_recalc() {
    use gridcraft_core::RangeRef;
    use gridcraft_model::{ExternalBook, ExternalSheet};
    let mut t = T::new();
    t.wb.external_books =
        vec![ExternalBook { opaque: true, sheets: vec![ExternalSheet { name: "Data".into(), ..Default::default() }], ..Default::default() }].into();
    let sh = t.wb.sheet_mut(0).unwrap();
    sh.cells.set(c("A1"), Cell { value: Value::Number(10.0), ..Cell::formula(Formula::new("=[1]Data!A1:A2")) });
    sh.spill_ranges.insert(c("A1"), RangeRef::parse("A1:A2").unwrap());
    sh.spill.insert(c("A2"), Value::Number(20.0));
    t.calc.recalc_all(&mut t.wb);
    assert_eq!((t.get("A1"), t.get("A2")), (Value::Number(10.0), Value::Number(20.0)));
}

#[test]
fn linked_dynamic_array_through_defined_name_keeps_saved_spill_values() {
    use gridcraft_core::RangeRef;
    use gridcraft_model::{DefinedName, ExternalBook, ExternalSheet};
    let mut t = T::new();
    t.wb.external_books =
        vec![ExternalBook { opaque: true, sheets: vec![ExternalSheet { name: "Data".into(), ..Default::default() }], ..Default::default() }].into();
    t.wb.names.push(DefinedName {
        name: "Price".into(),
        scope: None,
        formula: "'[1]Data'!A1:A2".into(),
        comment: String::new(),
        hidden: false,
        uid: Default::default(),
        legacy_grid: false,
    });
    let sh = t.wb.sheet_mut(0).unwrap();
    sh.cells.set(c("A1"), Cell { value: Value::Number(10.0), ..Cell::formula(Formula::new("=Price")) });
    sh.spill_ranges.insert(c("A1"), RangeRef::parse("A1:A2").unwrap());
    sh.spill.insert(c("A2"), Value::Number(20.0));
    t.calc.recalc_all(&mut t.wb);
    assert_eq!((t.get("A1"), t.get("A2")), (Value::Number(10.0), Value::Number(20.0)));
}

#[test]
fn linked_dynamic_array_through_an_external_name_keeps_saved_spill_values() {
    use gridcraft_core::RangeRef;
    use gridcraft_model::ExternalBook;
    let mut t = T::new();
    t.wb.external_books = vec![ExternalBook { opaque: true, ..Default::default() }].into();
    let sh = t.wb.sheet_mut(0).unwrap();
    sh.cells.set(c("A1"), Cell { value: Value::Number(10.0), ..Cell::formula(Formula::new("=[1]!Arr")) });
    sh.spill_ranges.insert(c("A1"), RangeRef::parse("A1:A2").unwrap());
    sh.spill.insert(c("A2"), Value::Number(20.0));
    t.calc.recalc_all(&mut t.wb);
    assert_eq!((t.get("A1"), t.get("A2")), (Value::Number(10.0), Value::Number(20.0)));
}

#[test]
fn a_kept_value_gives_way_when_what_the_formula_reads_here_changes() {
    use gridcraft_model::{ExternalBook, ExternalName};
    let mut t = T::new();
    let names = vec![ExternalName { name: "Broken".into(), sheet: None, refers_to: "#REF!".into() }];
    t.wb.external_books = vec![ExternalBook { names, ..Default::default() }].into();
    let saved = [
        ("A1", "5", Value::Number(5.0)),
        ("B1", "=IFERROR([1]!Broken,A1*3)", Value::Number(15.0)),
        ("C1", "=IF(A1>0,A1*2,[1]!Broken)", Value::Number(10.0)),
        ("D1", "=[1]!Broken+A1", Value::Number(25.0)),
        ("E1", "=SUM([1]!Broken,A1)", Value::Number(25.0)),
        ("F1", "=[1]!Broken", Value::Number(9.0)),
        ("G1", "=F1*2", Value::Number(18.0)),
    ];
    for (at, input, value) in saved {
        let mut cell = if input.starts_with('=') { Cell::formula(Formula::new(input)) } else { Cell::value(value.clone()) };
        cell.value = value;
        t.wb.sheet_mut(0).unwrap().cells.set(c(at), cell);
    }
    t.calc.recalc_all(&mut t.wb);
    let nums = |t: &T| ["B1", "C1", "D1", "E1", "F1", "G1"].map(|a| t.get(a));
    let n = Value::Number;
    // Loaded (or F9): what Excel saved stays.
    assert_eq!(nums(&t), [n(15.0), n(10.0), n(25.0), n(25.0), n(9.0), n(18.0)]);
    // An edit of a cell they read calculates them: the name is #REF!, as typed.
    t.set("A1", "-1");
    let r = Value::Error(CellError::Ref);
    assert_eq!(nums(&t), [n(-3.0), r.clone(), r.clone(), r, n(9.0), n(18.0)]);
    // F9 again: formulas that read only the link keep what they show.
    t.calc.recalc_all(&mut t.wb);
    assert_eq!((t.get("F1"), t.get("G1")), (n(9.0), n(18.0)));
}

#[test]
fn dde_and_ole_links_read_saved_items_and_keep_other_values() {
    use gridcraft_model::ExternalBook;
    let mut t = T::new();
    // [1] a DDE link with item ENE saved as 85.33; [2] an OLE link (or one whose part is missing).
    let dde = ExternalBook { opaque: true, items: vec![("ENE".into(), Value::Number(85.33))], ..Default::default() };
    let ole = ExternalBook { opaque: true, ..Default::default() };
    t.wb.external_books = vec![dde, ole].into();
    let saved = [
        ("A1", "=[1]!ENE", Value::Number(1.0)),
        ("A2", "=[1]!ene*2", Value::Number(2.0)),
        ("A3", "=[1]!NoValues", Value::Number(3.0)),
        ("A4", "=[2]!Item", Value::Number(4.0)),
        ("A5", "=[2]Sheet!A1+1", Value::Number(5.0)),
        ("A6", "=A1+A4", Value::Number(0.0)),
    ];
    for (at, formula, value) in saved {
        let mut cell = Cell::formula(Formula::new(formula));
        cell.value = value;
        t.wb.sheet_mut(0).unwrap().cells.set(c(at), cell);
    }
    t.calc.recalc_all(&mut t.wb);
    assert_eq!((t.num("A1"), t.num("A2")), (85.33, 170.66));
    assert_eq!([t.num("A3"), t.num("A4"), t.num("A5")], [3.0, 4.0, 5.0]);
    assert!((t.num("A6") - 89.33).abs() < 1e-9, "{}", t.num("A6"));
}

#[test]
fn array_formula_over_an_unsaved_dde_item_keeps_every_saved_value() {
    use gridcraft_model::ExternalBook;
    let mut t = T::new();
    // Excel's cached results in a public test workbook: `{=[2]!'0#CN: 2 16 5 14'}` entered over
    // DX4:DX17, with a DDE item saved without values, shows #REF! in every cell of the range, and
    // `=VALUE(DX5)` beside it is #REF!.
    t.wb.external_books = vec![ExternalBook { opaque: true, ..Default::default() }].into();
    let mut cse = Formula::new("=[1]!'0#CN: 2 16 5 14'");
    cse.array = gridcraft_core::RangeRef::parse("A1:A3");
    let r = Value::Error(CellError::Ref);
    let sh = t.wb.sheet_mut(0).unwrap();
    sh.cells.set(c("A1"), Cell { value: r.clone(), ..Cell::formula(cse) });
    // The reader keeps the cached values of the other cells of an array over a link here.
    sh.spill.insert(c("A2"), r.clone());
    sh.spill.insert(c("A3"), r.clone());
    sh.cells.set(c("B2"), Cell { value: r.clone(), ..Cell::formula(Formula::new("=VALUE(A2)")) });
    t.calc.recalc_all(&mut t.wb);
    assert_eq!([t.get("A1"), t.get("A2"), t.get("A3"), t.get("B2")], [r.clone(), r.clone(), r.clone(), r]);
}

#[test]
fn quoted_dde_items_read_their_saved_values() {
    use gridcraft_core::Array;
    use gridcraft_model::ExternalBook;
    let mut t = T::new();
    // An item that isn't a plain word is quoted in the formula (`''` for a quote), not in the link.
    let column = Value::from(Array::new(3, 1, vec![Value::text("first"), Value::text("second"), Value::text("third")]).unwrap());
    let items = vec![("'bid[slot]!ask'".into(), column), ("it's".into(), Value::Number(7.0))];
    t.wb.external_books = vec![ExternalBook { opaque: true, items, ..Default::default() }].into();
    t.set("A1", "=ROWS([1]!'''bid[slot]!ask''')");
    t.set("A2", "=INDEX([1]!'''bid[slot]!ask''',3)");
    t.set("A3", "=[1]!'it''s'*2");
    assert_eq!((t.num("A1"), t.get("A2"), t.num("A3")), (3.0, Value::text("third"), 14.0));
    t.set("B1", "=@[1]!'''bid[slot]!ask'''");
    let mut cse = Formula::new("=[1]!'''bid[slot]!ask'''");
    cse.array = gridcraft_core::RangeRef::parse("C1:C2");
    t.wb.sheet_mut(0).unwrap().cells.set(c("C1"), Cell::formula(cse));
    t.calc.cells_changed(&mut t.wb, &[(0, c("C1"))]);
    assert_eq!(
        [t.get("B1"), t.get("B2"), t.get("C1"), t.get("C2")],
        [Value::text("first"), Value::Empty, Value::text("first"), Value::text("second")]
    );
}

#[test]
fn if_family_range_arguments_with_a_deleted_linked_reference_are_ref() {
    let mut t = T::new();
    t.set("A1", "1");
    for (at, f) in [("B1", "=SUMIF([1]S!#REF!,1)"), ("B2", "=COUNTIFS([1]S!#REF!,1)"), ("B3", "=SUMIF(#REF!,1)")] {
        t.set(at, f);
        assert_eq!(t.get(at), Value::Error(CellError::Ref), "{f}");
    }
}

#[test]
fn references_into_linked_workbooks_keep_their_position_and_size() {
    use gridcraft_model::{ExternalBook, ExternalSheet};
    let mut t = T::new();
    // Data!A1:B6: a header row, then items a..e priced 10..14.
    let mut cells = vec![(c("A1"), Value::text("Item")), (c("B1"), Value::text("Price"))];
    for (i, item) in ["a", "b", "c", "d", "e"].into_iter().enumerate() {
        cells.push((CellRef::new(i as u32 + 1, 0), Value::text(item)));
        cells.push((CellRef::new(i as u32 + 1, 1), Value::Number(10.0 + i as f64)));
    }
    cells.sort_by_key(|(p, _)| *p);
    t.wb.external_books =
        vec![ExternalBook { sheets: vec![ExternalSheet { name: "Data".into(), cells, ..Default::default() }], ..Default::default() }].into();
    // `@` takes the cell on the formula's row (or column), as for this workbook's references.
    for at in ["D2", "D3", "D4", "D5", "D6"] {
        t.set(at, "=@[1]Data!B:B");
    }
    assert_eq!([t.num("D2"), t.num("D3"), t.num("D4"), t.num("D5"), t.num("D6")], [10.0, 11.0, 12.0, 13.0, 14.0]);
    t.set("F4", "=@[1]Data!B3:B6");
    t.set("F9", "=@[1]Data!B3:B6");
    t.set("B10", "=@[1]Data!A1:B1");
    assert_eq!((t.num("F4"), t.get("F9"), t.get("B10")), (12.0, Value::Error(CellError::Value), Value::text("Price")));
    // The reference keeps the size written, past the last saved cell.
    t.set("G1", "=ROWS([1]Data!A:A)");
    t.set("G2", "=ROWS([1]Data!A1:A100000)");
    t.set("G3", "=COLUMNS([1]Data!1:1)");
    t.set("G4", "=INDEX([1]Data!B:B,4)");
    t.set("G5", "=INDEX([1]Data!A:A,10)");
    t.set("G6", "=SUM([1]Data!B:B)+VLOOKUP(\"c\",[1]Data!A:B,2,FALSE)");
    t.set("G7", "=ISREF([1]Data!B2)");
    assert_eq!(
        (t.num("G1"), t.num("G2"), t.num("G3"), t.num("G4"), t.num("G5"), t.num("G6"), t.get("G7")),
        (1_048_576.0, 100_000.0, 16_384.0, 12.0, 0.0, 72.0, Value::Bool(true))
    );
    t.set("G8", "=SUM(TRIMRANGE([1]Data!B:B))");
    assert_eq!(t.num("G8"), 60.0);
    // INDIRECT reads another workbook only while it is open.
    t.set("H1", "=INDIRECT(\"[1]Data!B2\")");
    assert_eq!(t.get("H1"), Value::Error(CellError::Ref));
}

#[test]
fn linked_sheets_saved_without_cells_keep_the_saved_values() {
    use gridcraft_model::{ExternalBook, ExternalSheet};
    let mut t = T::new();
    // The link names the sheets but saved no `sheetData` for them: nothing to calculate with.
    let missing = |name: &str| ExternalSheet { name: name.into(), missing: true, ..Default::default() };
    let saved_one = ExternalSheet { name: "Kept".into(), cells: vec![(c("A1"), Value::Number(3.0))], ..Default::default() };
    t.wb.external_books = vec![ExternalBook { sheets: vec![missing("Rates"), missing("Census"), saved_one], ..Default::default() }].into();
    let saved = [
        ("A1", "=[1]Rates!$W$29", Value::text("")),
        ("A2", "='[1]Census'!B33", Value::Number(1.0)),
        ("A3", "=SUM([1]Census!A1:A9)+1", Value::Number(7.0)),
        ("A4", "=A2+[1]Kept!A1", Value::Number(0.0)),
    ];
    for (at, formula, value) in saved {
        let mut cell = Cell::formula(Formula::new(formula));
        cell.value = value;
        t.wb.sheet_mut(0).unwrap().cells.set(c(at), cell);
    }
    for _ in 0..2 {
        t.calc.recalc_all(&mut t.wb);
        assert_eq!((t.get("A1"), t.num("A2"), t.num("A3")), (Value::text(""), 1.0, 7.0));
        // A sheet the link did save is read, and formulas over kept values see them.
        assert_eq!(t.num("A4"), 4.0);
    }
}

#[test]
fn lookups_distinguish_failed_linked_caches_from_local_index_errors() {
    use gridcraft_model::{ExternalBook, ExternalSheet};
    let mut t = T::new();
    // Synthetic failed sheet with no cached cells. The opspackage cache shows #N/A when the
    // lookup index itself reads an uncached cell (#REF!) of the failed table's sheet.
    let data = ExternalSheet { name: "Data".into(), refresh_error: true, ..Default::default() };
    t.wb.external_books = vec![ExternalBook { sheets: vec![data], ..Default::default() }].into();
    t.set("A1", "46349");
    t.set("B1", "=VLOOKUP(A1,[1]Data!$E$1:$FM$65536,[1]Data!$FI$1)");
    t.set("B2", "=-VLOOKUP(A1,'[1]Data'!$B$4:$AM$3999,'[1]Data'!$AA$1,FALSE)");
    t.set("B3", "=HLOOKUP(A1,[1]Data!$A$1:$Z$9,[1]Data!$A$12)");
    t.set("B4", "=SUMPRODUCT([1]Data!C1:C9,[1]Data!D1:D9)");
    t.set("B8", "=VLOOKUP(1/0,[1]Data!$A$1:$B$9,2)");
    t.set("B9", "=VLOOKUP(A1,[1]Data!A1:B9,1/0,FALSE)");
    t.set("B10", "=VLOOKUP(A1,[1]Data!A1:B9,2,#NAME?)");
    t.set("B11", "=HLOOKUP(A1,[1]Data!A1:B9,10,FALSE)");
    let na = Value::Error(CellError::NA);
    assert_eq!([t.get("B1"), t.get("B2"), t.get("B3")], [na.clone(), na.clone(), na]);
    assert_eq!((t.get("B4"), t.get("B8")), (Value::Error(CellError::Ref), Value::Error(CellError::Div0)));
    assert_eq!(
        [t.get("B9"), t.get("B10"), t.get("B11")],
        [Value::Error(CellError::Div0), Value::Error(CellError::Name), Value::Error(CellError::Ref)]
    );
    // The Enron larryoptmodel.xlsx cache keeps a computed index error on a miss, including
    // when the error comes from an inner HLOOKUP; a cell-read index is resolved only on a hit.
    for (at, v) in [("D1", "x"), ("D2", "y"), ("E1", "1"), ("E2", "2"), ("D3", "=1/0")] {
        t.set(at, v);
    }
    t.set("B5", "=VLOOKUP(\"y\",D1:E2,1/0,FALSE)");
    t.set("B6", "=VLOOKUP(\"z\",D1:E2,1/0,FALSE)");
    t.set("B7", "=VLOOKUP(\"z\",{\"x\",1;\"y\",2},#NAME?,FALSE)");
    t.set("B12", "=VLOOKUP(\"z\",D1:E2,HLOOKUP(1/0,D1:E2,2,FALSE),FALSE)");
    t.set("B13", "=HLOOKUP(\"z\",D1:E2,HLOOKUP(1/0,D1:E2,2,FALSE),FALSE)");
    t.set("B14", "=VLOOKUP(\"z\",D1:E2,D3,FALSE)");
    t.set("B15", "=VLOOKUP(\"z\",D1:E2,9,FALSE)");
    t.set("B16", "=VLOOKUP(\"z\",{\"x\",1;\"y\",2},9,FALSE)");
    let div0 = Value::Error(CellError::Div0);
    assert_eq!([t.get("B5"), t.get("B6"), t.get("B7")], [div0.clone(), div0.clone(), Value::Error(CellError::Name)]);
    assert_eq!([t.get("B12"), t.get("B13")], [div0.clone(), div0]);
    assert_eq!([t.get("B14"), t.get("B15"), t.get("B16")], [const { Value::Error(CellError::NA) }; 3]);
}

#[test]
fn lookup_multi_area_index_errors_on_reference_and_evaluated_tables() {
    let mut t = T::new();
    for (at, input) in [("D1", "1"), ("D2", "2"), ("E1", "10"), ("E2", "20"), ("G3", "=1/0"), ("G4", "=NA()")] {
        t.set(at, input);
    }
    // A reference table cannot dereference a multi-area index. An evaluated table lifts it in a
    // dynamic formula; a legacy array rejects it (below).
    t.set("A1", "=VLOOKUP(9,D1:E2,(G3,G4),FALSE)");
    t.set("A2", "=VLOOKUP(9,{1,10;2,20},(G3,G4),FALSE)");
    t.set("A3", "=VLOOKUP(2,D1:E2,(G3,G4),FALSE)");
    t.set("A4", "=VLOOKUP(2,{1,10;2,20},(D1,D2),FALSE)");
    assert_eq!(
        ["A1", "A2", "B2", "A3", "A4", "B4"].map(|at| t.get(at)),
        [
            Value::Error(CellError::NA),
            Value::Error(CellError::NA),
            Value::Error(CellError::NA),
            Value::Error(CellError::Ref),
            Value::Number(2.0),
            Value::Number(20.0),
        ],
    );
}

#[test]
fn legacy_array_lookup_rejects_multi_area_index_on_hit_only() {
    // Excel for Mac 16.115.2, object-model measurement of a synthetic workbook. The HLOOKUP
    // variant transposes the table and index references to exercise the same rule by row.
    for (func, d2, e1, table, index) in [("VLOOKUP", "2", "10", "{1,10;2,20}", "(D1,D2)"), ("HLOOKUP", "10", "2", "{1,2;10,20}", "(D1,E1)")] {
        let mut t = T::new();
        for (at, input) in [("D1", "1"), ("D2", d2), ("E1", e1), ("E2", "20"), ("G3", "=1/0"), ("G4", "=NA()")] {
            t.set(at, input);
        }
        t.set_legacy_array("A1", &format!("={func}(2,{table},{index},FALSE)"), "A1:B1");
        let reference_error = Value::Error(CellError::Ref);
        assert_eq!([t.get("A1"), t.get("B1")], [reference_error.clone(), reference_error.clone()], "{func}");

        t.set_legacy_array("A2", &format!("={func}(9,D1:E2,(G3,G4),FALSE)"), "A2");
        t.set_legacy_array("A3", &format!("={func}(9,{table},(G3,G4),FALSE)"), "A3:B3");
        t.set_legacy_array("A4", &format!("={func}(2,D1:E2,(G3,G4),FALSE)"), "A4");
        assert_eq!([t.get("A2"), t.get("A3"), t.get("B3")], [const { Value::Error(CellError::NA) }; 3], "{func}");
        assert_eq!(t.get("A4"), reference_error, "{func}");
    }
}

#[test]
fn legacy_lookup_truncates_cell_text_indexes_before_bounds() {
    // Excel for Mac 16.115.2, object-model measurement of a synthetic workbook. HLOOKUP
    // transposes the table. Each lookup is a single-cell legacy array formula.
    for (func, d2, e1) in [("VLOOKUP", "2", "10"), ("HLOOKUP", "10", "2")] {
        let mut t = T::new();
        for (at, input) in [("D1", "1"), ("D2", d2), ("E1", e1), ("E2", "20")] {
            t.set(at, input);
        }
        let value_error = Value::Error(CellError::Value);
        for (i, (input, expected)) in [
            ("'-0.5", value_error.clone()),
            ("'1.5", Value::Number(2.0)),
            ("'.9", value_error.clone()),
            ("' 0.9", value_error.clone()),
            ("'90%", value_error.clone()),
            ("'0.5e0", value_error.clone()),
            ("=\"0.9\"", value_error),
            ("'2", Value::Number(20.0)),
            ("'1.0", Value::Number(2.0)),
        ]
        .into_iter()
        .enumerate()
        {
            let row = i + 1;
            let at = format!("A{row}");
            t.set(&format!("H{row}"), input);
            let formula = format!("={func}(2,D1:E2,H{row},FALSE)");
            t.set_legacy_array(&at, &formula, &at);
            assert_eq!(t.get(&at), expected, "{formula} with index {input}");
        }
    }
}

#[test]
fn legacy_array_lookup_index_rules_cover_inferred_index_shapes() {
    // Inferred from the measured union and text cases: every index that evaluates to more
    // than one area is rejected on a hit, while one-area indexes keep their array lifting, and
    // cell text is read as any text-to-number coercion reads it.
    let mut t = T::new();
    t.wb.sheets.push(std::sync::Arc::new(gridcraft_model::Sheet::new("Sheet2")));
    for (at, input) in [("D1", "1"), ("D2", "2"), ("K1", "=SEQUENCE(2)"), ("H1", "'1.5e0"), ("H2", "'$1.50"), ("H3", "'(1)")] {
        t.set(at, input);
    }
    for (name, formula) in [("Two", "Sheet1!$D$1,Sheet1!$D$2"), ("One", "Sheet1!$D$1:$D$2")] {
        t.wb.names.push(gridcraft_model::DefinedName {
            name: name.into(),
            scope: None,
            formula: formula.into(),
            comment: String::new(),
            hidden: false,
            uid: Default::default(),
            legacy_grid: false,
        });
    }
    let reference_error = Value::Error(CellError::Ref);
    for (row, index, expected) in [
        (1, "Two", [reference_error.clone(), reference_error.clone()]),
        (2, "CHOOSE(1,(D1,D2))", [reference_error.clone(), reference_error.clone()]),
        (3, "Sheet1:Sheet2!D2", [reference_error.clone(), reference_error]),
        (4, "One", [Value::Number(2.0), Value::Number(2.0)]),
        (5, "D1:D2", [Value::Number(2.0), Value::Number(2.0)]),
        (6, "K1#", [Value::Number(2.0), Value::Number(2.0)]),
    ] {
        let formula = format!("=VLOOKUP(2,{{1,10;2,20}},{index},FALSE)");
        t.set_legacy_array(&format!("A{row}"), &formula, &format!("A{row}:B{row}"));
        assert_eq!([t.get(&format!("A{row}")), t.get(&format!("B{row}"))], expected, "{formula}");
    }
    for (row, expected) in [(1, Value::Number(2.0)), (2, Value::Number(2.0)), (3, Value::Error(CellError::Value))] {
        let at = format!("F{row}");
        t.set_legacy_array(&at, &format!("=VLOOKUP(2,{{1,10;2,20}},H{row},FALSE)"), &at);
        assert_eq!(t.get(&at), expected, "H{row}");
    }
}

#[test]
fn legacy_lookup_array_mode_preserves_error_precedence() {
    // Excel for Mac 16.115.2, object-model measurement of a synthetic workbook with
    // a mode column containing FALSE, invalid text, and TRUE.
    let mut t = T::new();
    for (at, input) in [("D1", "1"), ("D2", "2"), ("E1", "10"), ("E2", "20"), ("H1", "=FALSE()"), ("H2", "x"), ("H3", "=TRUE()")] {
        t.set(at, input);
    }
    t.set_legacy_array("A1", "=VLOOKUP(2,D1:E2,2,H1:H3)", "A1:A3");
    t.set_legacy_array("A4", "=VLOOKUP(2,D1:E2,1/0,H1:H3)", "A4:A6");
    assert_eq!([t.get("A1"), t.get("A2"), t.get("A3")], [Value::Number(20.0), Value::Error(CellError::Value), Value::Number(20.0)]);
    assert_eq!([t.get("A4"), t.get("A5"), t.get("A6")], [const { Value::Error(CellError::Div0) }; 3]);
}

// Excel for Mac 16.115.2, Batch 5 lookup-vlookup and lookup-hlookup: the rows and expected
// displayed errors/values below follow the reports, including the text-index readbacks.
#[test]
fn lookup_argument_order_matches_batch5() {
    use CellError::{Div0, NA, Name, Ref, Value as ValueError};

    let indexes = ["2", "1/0", "#NAME?", "5", "0", "$G$1", "$G$2", "$G$3", "$G$4"];
    let hit = [None, Some(Div0), Some(Name), Some(Ref), Some(ValueError), Some(Ref), Some(ValueError), Some(Ref), Some(Ref)];
    let miss = [Some(NA), Some(Div0), Some(Name), Some(NA), Some(NA), Some(NA), Some(NA), Some(NA), Some(NA)];
    let invalid_mode = [
        Some(ValueError),
        Some(Div0),
        Some(Name),
        Some(ValueError),
        Some(ValueError),
        Some(ValueError),
        Some(ValueError),
        Some(ValueError),
        Some(ValueError),
    ];
    let cases = [
        (2, "FALSE", hit),
        (9, "FALSE", miss),
        (2, "TRUE", hit),
        (9, "TRUE", hit),
        (0, "TRUE", miss),
        (2, r#""x""#, invalid_mode),
        (9, r#""x""#, invalid_mode),
    ];
    let mut mismatches = Vec::new();
    for (func, d2, e1, array) in [("VLOOKUP", "2", "10", "{1,10;2,20}"), ("HLOOKUP", "10", "2", "{1,2;10,20}")] {
        let mut t = T::new();
        for (at, input) in [("D1", "1"), ("D2", d2), ("E1", e1), ("E2", "20"), ("G1", "abc"), ("G2", "'0.9"), ("G3", "=1/0"), ("G4", "=NA()")] {
            t.set(at, input);
        }
        assert_eq!(t.get("G2"), Value::text("0.9"));
        // The measured reference table (column A), then the same table as an array constant
        // (column B), which takes the evaluated-table path rather than the reference one.
        for (col, table) in [("A", "$D$1:$E$2"), ("B", array)] {
            let formulas = cases.into_iter().flat_map(|(key, mode, expected)| {
                indexes
                    .into_iter()
                    .zip(expected)
                    .map(move |(index, error)| (format!("={func}({key},{table},{index},{mode})"), error.map_or(Value::Number(20.0), Value::Error)))
            });
            let array_control = (func == "VLOOKUP" && col == "A").then(|| ("=VLOOKUP(9,{1,2;3,4},#NAME?,FALSE)".to_owned(), Value::Error(Name)));
            for (i, (formula, expected)) in formulas.chain(array_control).enumerate() {
                let at = format!("{col}{}", i + 1);
                t.set(&at, &formula);
                let got = t.get(&at);
                if got != expected {
                    mismatches.push(format!("{at} {formula}: expected {expected:?}, got {got:?}"));
                }
            }
        }
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

#[test]
fn lookup_error_precedence_applies_to_each_lifted_index() {
    let mut t = T::new();
    t.set("A1", "x");
    t.set("B1", "1");
    for (col, table) in [("D", "A1:B1"), ("E", r#"{"x",1}"#)] {
        t.set(&format!("{col}1"), &format!(r#"=VLOOKUP("z",{table},{{#DIV/0!;2;9}},FALSE)"#));
        t.set(&format!("{col}4"), &format!(r#"=VLOOKUP("z",{table},1/0,#NAME?)"#));
        let got = [1, 2, 3, 4].map(|r| t.get(&format!("{col}{r}")));
        assert_eq!(got, [CellError::Div0, CellError::NA, CellError::NA, CellError::Name].map(Value::Error), "{table}");
        t.set(&format!("{col}5"), &format!(r#"=VLOOKUP("z",{table},{{#DIV/0!;2;9}},"x")"#));
        let got = [5, 6, 7].map(|r| t.get(&format!("{col}{r}")));
        assert_eq!(got, [CellError::Div0, CellError::Value, CellError::Value].map(Value::Error), "{table}");
    }
}

#[test]
fn lookups_into_unreadable_links_still_lift_over_arrays() {
    use gridcraft_model::{ExternalBook, ExternalSheet};
    let mut t = T::new();
    let sheet = ExternalSheet { name: "Data".into(), refresh_error: true, ..Default::default() };
    t.wb.external_books = vec![ExternalBook { sheets: vec![sheet], ..Default::default() }].into();
    t.set("A1", "=VLOOKUP({1;#DIV/0!},[1]Data!A1:B2,{2;2},FALSE)");
    t.set("C1", "=HLOOKUP(1,[1]Data!A1:B2,2,{TRUE,FALSE})");
    t.set("E1", "=VLOOKUP(1,[1]Data!A1:B2,{#REF!;#DIV/0!},FALSE)");
    t.set("F1", "=HLOOKUP(1,[1]Data!A1:B2,2,#NAME?)");
    t.set("G1", "=VLOOKUP(1,[1]Data!A1:B2,#REF!,#NAME?)");
    let na = Value::Error(CellError::NA);
    assert_eq!([t.get("A1"), t.get("A2")], [na.clone(), Value::Error(CellError::Div0)]);
    assert_eq!([t.get("C1"), t.get("D1")], [na.clone(), na]);
    assert_eq!([t.get("E1"), t.get("E2"), t.get("F1")], [Value::Error(CellError::NA), Value::Error(CellError::Div0), Value::Error(CellError::Name)]);
    assert_eq!(t.get("G1"), Value::Error(CellError::Ref));
}

/// X15's argument coercion holds over a linked table too: an index read from a cell as text that
/// isn't a whole number is `#REF!`, and a search mode read from a cell as text is `#VALUE!`.
#[test]
fn lookups_into_linked_tables_coerce_cell_arguments_as_local_ones() {
    use gridcraft_model::{ExternalBook, ExternalSheet};
    let mut t = T::new();
    let data = ExternalSheet { name: "Data".into(), cells: vec![(c("A1"), Value::text("x")), (c("B1"), Value::Number(10.0))], ..Default::default() };
    t.wb.external_books = vec![ExternalBook { sheets: vec![data], ..Default::default() }].into();
    t.set("D1", "abc");
    t.set("D2", "=\"TRUE\"");
    t.set("D3", "=\"2\"");
    t.set("D4", "=1/0");
    for (at, table) in [("A", "[1]Data!A1:B2"), ("B", "F1:G2")] {
        t.set(&format!("{at}1"), &format!("=VLOOKUP(\"x\",{table},D1,FALSE)"));
        t.set(&format!("{at}2"), &format!("=VLOOKUP(\"x\",{table},2,D2)"));
        t.set(&format!("{at}3"), &format!("=VLOOKUP(\"x\",{table},D3,FALSE)"));
        t.set(&format!("{at}4"), &format!("=VLOOKUP(\"x\",{table},D4,FALSE)"));
    }
    t.set("F1", "x");
    t.set("G1", "10");
    for col in ["A", "B"] {
        let got = [1, 2, 3, 4].map(|r| t.get(&format!("{col}{r}")));
        assert_eq!(got, [Value::Error(CellError::Ref), Value::Error(CellError::Value), Value::Number(10.0), Value::Error(CellError::Ref)], "{col}");
    }
    // Direct linked tables keep X15's linked coercion; Batch 5 only measured local tables.
    t.set("D5", "'0.9");
    t.set("A5", "=VLOOKUP(\"x\",[1]Data!A1:B2,D5,FALSE)");
    assert_eq!(t.get("A5"), Value::Error(CellError::Ref));
}

#[test]
fn linked_blank_cells_are_not_uncached_cells() {
    use gridcraft_model::{ExternalBook, ExternalSheet};
    let mut t = T::new();
    let failed = ExternalSheet { name: "Failed".into(), refresh_error: true, cells: vec![(c("A1"), Value::Empty)], ..Default::default() };
    let empty = ExternalSheet { name: "Empty".into(), ..Default::default() };
    t.wb.external_books = vec![ExternalBook { sheets: vec![failed, empty], ..Default::default() }].into();
    for (at, formula) in [
        ("A1", "=ISBLANK([1]Failed!A1)"),
        ("B1", "=ISBLANK([1]Failed!A1:A2)"),
        ("C1", "=VLOOKUP(1,[1]Failed!A1:B2,#REF!,FALSE)"),
        ("D1", "=VLOOKUP(1,[1]Empty!A1:B2,#REF!,FALSE)"),
    ] {
        t.set(at, formula);
    }
    assert_eq!([t.get("A1"), t.get("B1"), t.get("B2")], [Value::Bool(true), Value::Bool(true), Value::Bool(false)]);
    assert_eq!([t.get("C1"), t.get("D1")], [const { Value::Error(CellError::Ref) }; 2]);
}

#[test]
fn approximate_lookups_over_a_whole_linked_column_search_the_whole_column() {
    use gridcraft_model::{ExternalBook, ExternalSheet};
    let mut t = T::new();
    // Sort!C10:C147: a 3, a heading, ascending dates 35462.. in C12:C142, then 5s in C143:C147;
    // D holds a value only beside the dates.
    let mut cells = vec![(c("C10"), Value::Number(3.0)), (c("C11"), Value::text("ER Date"))];
    for r in 12..=142u32 {
        cells.push((CellRef::new(r - 1, 2), Value::Number(35_462.0 + 91.0 * f64::from(r - 12))));
        cells.push((CellRef::new(r - 1, 3), Value::Number(f64::from(r))));
    }
    for r in 143..=147u32 {
        cells.push((CellRef::new(r - 1, 2), Value::Number(5.0)));
    }
    cells.sort_by_key(|(p, _)| *p);
    t.wb.external_books =
        vec![ExternalBook { sheets: vec![ExternalSheet { name: "Sort".into(), cells: cells.clone(), ..Default::default() }], ..Default::default() }]
            .into();
    // Excel's bisection starts at the middle of the column, far past the saved cells: its first
    // probe is the last number saved, a 5 below the key, so it answers with C147's row.
    t.set("A1", "=VLOOKUP(35797,[1]Sort!$C:$Z,2,TRUE)");
    t.set("A2", "=LOOKUP(35797,[1]Sort!$C:$C,[1]Sort!$D:$D)");
    t.set("A3", "=LOOKUP(35797,[1]Sort!$C:$D)");
    t.set("A4", "=HLOOKUP(5,[1]Sort!$1:$2,2)");
    assert_eq!([t.num("A1"), t.num("A2"), t.num("A3")], [0.0, 0.0, 0.0]);
    assert_eq!(t.get("A4"), Value::Error(CellError::NA));
    // A block of the size written is searched as such.
    t.set("A5", "=VLOOKUP(35797,[1]Sort!$C$1:$D$147,2,TRUE)");
    assert_eq!(t.num("A5"), 15.0);
    // This workbook's own whole columns are searched over the used range, as before.
    for (p, v) in cells {
        let text = match v {
            Value::Number(n) => n.to_string(),
            Value::Text(s) => s.to_string(),
            _ => continue,
        };
        t.set(&p.to_string(), &text);
    }
    t.set("A6", "=VLOOKUP(35797,$C:$D,2,TRUE)");
    assert_eq!(t.num("A6"), 15.0);
}

#[test]
fn offset_refuses_a_base_in_a_linked_workbook() {
    use gridcraft_model::{ExternalBook, ExternalSheet};
    let mut t = T::new();
    // Curve!D8:D10 = 37 and Backup!D38 = 39: the saved link has every cell OFFSET would read,
    // but Excel takes the ISERROR branch while the source workbook is closed (enron
    // "West NatGas Prices 1031", PowerPrices!D9).
    let curve = (8..=10).map(|r| (CellRef::new(r - 1, 3), Value::Number(37.0))).collect();
    let backup = vec![(c("D38"), Value::Number(39.0))];
    t.wb.external_books = vec![ExternalBook {
        sheets: vec![
            ExternalSheet { name: "Curve".into(), cells: curve, ..Default::default() },
            ExternalSheet { name: "Backup".into(), cells: backup, ..Default::default() },
        ],
        ..Default::default()
    }]
    .into();
    t.set("A1", "=OFFSET([1]Curve!$D$6,2,0,3,1)");
    t.set("A2", "=IF(ISERROR(AVERAGE(OFFSET([1]Curve!$D$6,2,0,3,1))),[1]Backup!$D$38,0)");
    t.set("A3", "=SUM(OFFSET(B1,0,0,2,1))");
    assert_eq!((t.get("A1"), t.num("A2"), t.num("A3")), (Value::Error(CellError::Value), 39.0, 0.0));
}

#[test]
fn if_family_ranges_inside_lambdas_stay_references() {
    // MAP/BYROW hand their LAMBDA ranges of this workbook: COUNTIF and SUMIF take them.
    let mut t = T::new();
    for (at, v) in [("E1", "1"), ("F1", "-2"), ("G1", "3"), ("E2", "-1"), ("F2", "5"), ("G2", "6")] {
        t.set(at, v);
    }
    t.set("H1", "=BYROW(E1:G2,LAMBDA(r,COUNTIF(r,\">0\")))");
    t.set("I1", "=MAP(E1:E2,LAMBDA(x,SUMIF(x,\">0\")))");
    assert_eq!((t.num("H1"), t.num("H2"), t.num("I1"), t.num("I2")), (2.0, 2.0, 1.0, 0.0));
}

#[test]
fn xlookup_returns_a_reference() {
    let mut t = T::new();
    for (i, (k, v)) in [("a", 1), ("b", 2), ("c", 3), ("d", 4)].iter().enumerate() {
        t.set(&format!("A{}", i + 1), k);
        t.set(&format!("B{}", i + 1), &v.to_string());
    }
    t.set("D1", "=SUM(XLOOKUP(\"b\",A1:A4,B1:B4):XLOOKUP(\"d\",A1:A4,B1:B4))");
    assert_eq!(t.num("D1"), 9.0);
    t.set("D2", "=SUM(B1:XLOOKUP(\"c\",A1:A4,B1:B4))");
    assert_eq!(t.num("D2"), 6.0);
    t.set("D3", "=CELL(\"address\",XLOOKUP(\"c\",A1:A4,B1:B4))");
    assert_eq!(t.get("D3"), Value::from("$B$3"));
    // Not found: if_not_found, else #N/A, as before.
    t.set("D4", "=XLOOKUP(\"z\",A1:A4,B1:B4,\"none\")");
    assert_eq!(t.get("D4"), Value::from("none"));
    t.set("D5", "=XLOOKUP(\"z\",A1:A4,B1:B4)");
    assert_eq!(t.get("D5"), Value::Error(CellError::NA));
    // A match on an empty cell is a blank reference: ISBLANK is TRUE and & adds nothing (#374).
    t.set("A5", "e");
    t.set("D6", "=ISBLANK(XLOOKUP(\"e\",A1:A5,B1:B5))");
    assert_eq!(t.get("D6"), Value::Bool(true));
    t.set("D7", "=\"x\"&XLOOKUP(\"e\",A1:A5,B1:B5)&\"y\"");
    assert_eq!(t.get("D7"), Value::from("xy"));
    // An empty match_mode keeps the search_mode after it: search last to first.
    t.set("A6", "b");
    t.set("B6", "20");
    t.set("D8", "=XLOOKUP(\"b\",A1:A6,B1:B6,,,-1)");
    assert_eq!(t.num("D8"), 20.0);
    t.set("D9", "=XLOOKUP(\"b\",A1:A6,B1:B6)");
    assert_eq!(t.num("D9"), 2.0);
}

/// CELL's `info_type` is read in the language of the locale in effect: French Excel takes
/// `"adresse"` (poi StringContinueRecords.xls caches `$AV$3` for it), English gives `#VALUE!`.
#[test]
fn cell_info_type_is_read_in_the_language_of_the_locale() {
    use gridcraft_core::locale::{FR_FR, scoped};
    fn at(t: &mut T, formula: &str) -> Value {
        t.set("D1", formula);
        t.get("D1")
    }
    let mut t = T::new();
    t.set("B3", "x");
    assert_eq!(at(&mut t, "=CELL(\"address\",B3)"), Value::from("$B$3"));
    assert_eq!(at(&mut t, "=CELL(\"adresse\",B3)"), Value::Error(CellError::Value));
    scoped(&FR_FR, || {
        assert_eq!(at(&mut t, "=CELL(\"adresse\",B3)"), Value::from("$B$3"));
        assert_eq!(at(&mut t, "=CELL(\"ADRESSE\",B3)"), Value::from("$B$3"));
        assert_eq!(at(&mut t, "=CELL(\"ligne\",B3)"), Value::Number(3.0));
        assert_eq!(at(&mut t, "=CELL(\"col\",B3)"), Value::Number(2.0));
        assert_eq!(at(&mut t, "=CELL(\"contenu\",B3)"), Value::from("x"));
        assert_eq!(at(&mut t, "=CELL(\"type\",B3)"), Value::from("l"));
        // Only the spellings of Microsoft's French page: not the English ones, not `colonne`.
        assert_eq!(at(&mut t, "=CELL(\"address\",B3)"), Value::Error(CellError::Value));
        assert_eq!(at(&mut t, "=CELL(\"colonne\",B3)"), Value::Error(CellError::Value));
    });
}

#[test]
fn long_chain() {
    let mut t = T::new();
    t.set("A1", "1");
    for r in 2..=3000 {
        t.set(&format!("A{r}"), &format!("=A{}+1", r - 1));
    }
    assert_eq!(t.num("A3000"), 3000.0);
    t.set("A1", "10");
    assert_eq!(t.num("A3000"), 3009.0);
}

#[test]
fn index_with_arrays_of_positions() {
    let mut t = T::new();
    for (i, row) in [[1, 2, 3], [4, 5, 6], [7, 8, 9]].iter().enumerate() {
        for (j, v) in row.iter().enumerate() {
            t.set(&format!("{}{}", ["A", "B", "C"][j], i + 1), &v.to_string());
        }
    }
    t.set("E1", "=INDEX(A1:C3,{1;3},{1,3})");
    assert_eq!([t.num("E1"), t.num("F1"), t.num("E2"), t.num("F2")], [1.0, 3.0, 7.0, 9.0]);
    t.set("E4", "=SUM(INDEX(A1:C3,{1,2,3},2))");
    assert_eq!(t.num("E4"), 15.0);
    t.set("E5", "=INDEX({10,20,30},{3,1})");
    assert_eq!([t.num("E5"), t.num("F5")], [30.0, 10.0]);
    t.set("E7", "=INDEX(A1:C3,2,3)");
    assert_eq!(t.num("E7"), 6.0);
}

#[test]
fn index_area_number_overflow() {
    let mut t = T::new();
    t.set("A1", "7");
    t.set("D1", "9");
    for (area, expected) in [("1", 7.0), ("2", 9.0)] {
        t.set("G5", &format!("=INDEX((A1:B2,D1:E2),1,1,{area})"));
        assert_eq!(t.num("G5"), expected, "area {area}");
    }
    for area in ["3", "1E300", "-1", "-1E300"] {
        t.set("G5", &format!("=INDEX((A1:B2,D1:E2),1,1,{area})"));
        assert_eq!(t.get("G5"), Value::Error(CellError::Ref), "area {area}");
    }
}

/// INDEX with one index, as observed in Excel: a 2-D reference needs both indexes (#REF!), a
/// column array gives a 1×1 array (TYPE 64), a row array or 1-D reference gives one value.
#[test]
fn index_with_one_index() {
    let mut t = T::new();
    for (i, v) in [10, 20, 30].iter().enumerate() {
        t.set(&format!("A{}", i + 1), &v.to_string());
    }
    let mut k = 1;
    for r in 5..=7 {
        for col in ["A", "B", "C"] {
            t.set(&format!("{col}{r}"), &k.to_string());
            k += 1;
        }
    }
    for (row, (formula, expected)) in [
        // Column arrays keep Excel's 1×1 array; row arrays and explicit columns give a value.
        ("=INDEX({10;20;30},2)", 20.0),
        ("=TYPE(INDEX({10;20;30},2))", 64.0),
        ("=TYPE(INDEX(SEQUENCE(3),2))", 64.0),
        ("=TYPE(INDEX({10;20;30},2,1))", 1.0),
        ("=TYPE(INDEX({10,20,30},2))", 1.0),
        ("=TYPE(INDEX(INDEX({10;20;30},2),1))", 1.0),
        ("=SUM(INDEX({10;20;30},2))", 20.0),
        // 1-D references with one index are single-cell references.
        ("=TYPE(INDEX(A1:A3,2))", 1.0),
        ("=SUM(INDEX(A1:A3,1):INDEX(A1:A3,3))", 60.0),
        ("=SUM(INDEX((A1:A3,A5:C7),2))", 20.0),
        // A 2-D array with one index is the row.
        ("=SUM(INDEX({1,2;3,4},2))", 7.0),
        ("=SUM(INDEX({1,2;3,4},0))", 10.0),
        // A 2-D reference with an empty (not omitted) column argument is the row.
        ("=SUM(INDEX(A5:C7,2,))", 15.0),
        ("=SUM(INDEX(A5:C7,2,,1))", 15.0),
        ("=COLUMNS(INDEX((A1:A3,A5:C7),2,,2))", 3.0),
        ("=INDEX(A5:C7,2,2)", 5.0),
        // A 2-D reference with one index is #REF!, and the error carries through.
        ("=TYPE(INDEX(A5:C7,2))", 16.0),
        ("=ISREF(INDEX(A5:C7,2))", 0.0),
    ]
    .iter()
    .enumerate()
    {
        let at = format!("J{}", row * 4 + 1);
        t.set(&at, formula);
        let got = match t.get(&at) {
            Value::Bool(b) => f64::from(u8::from(b)),
            v => v.as_f64().unwrap_or_else(|| panic!("{formula} = {v:?}")),
        };
        assert_eq!(got, *expected, "{formula}");
    }
    for formula in [
        "=INDEX(A5:C7,2)",
        "=INDEX(A5:C7,0)",
        "=INDEX(A5:C7,1.9)",
        "=INDEX(A5:C7,)",
        "=INDEX(A5:B6,1)",
        "=INDEX(A5:C7,2)+1",
        "=SUM(INDEX(A5:C7,{1;2}))",
        "=ROWS(INDEX(INDEX(A5:C7,2),3))",
        "=SUM(A5:INDEX(A5:C7,2))",
        "=SUM(INDEX(A5:C7,2):C7)",
    ] {
        t.set("L1", formula);
        assert_eq!(t.get("L1"), Value::Error(CellError::Ref), "{formula}");
    }
    t.set("L1", "=INDEX(A5:C7,{1;2})");
    assert_eq!([t.get("L1"), t.get("L2")], [Value::Error(CellError::Ref), Value::Error(CellError::Ref)]);
    t.set("L1", "=IFERROR(INDEX(A5:C7,2),\"e\")");
    assert_eq!(t.get("L1"), Value::from("e"));
    // A bad position is still #VALUE!.
    t.set("L1", "=INDEX(A5:C7,\"x\")");
    assert_eq!(t.get("L1"), Value::Error(CellError::Value));
}

#[test]
fn errors_and_cycles() {
    let mut t = T::new();
    t.set("A1", "=1/0");
    assert_eq!(t.get("A1"), Value::Error(CellError::Div0));
    t.set("B1", "=B2");
    t.set("B2", "=B1");
    assert!(t.get("B1").is_error());
    t.set("C1", "=NOSUCHFN(1)");
    assert_eq!(t.get("C1"), Value::Error(CellError::Name));
    // `_xludf.` marks a user-defined function, never the built-in of the same name (#726).
    for f in ["=_xludf.CONCAT(\"a\",\"b\")", "=_xludf.SUM(1,2)", "=_xludf.EOMONTH()"] {
        t.set("C3", f);
        assert_eq!(t.get("C3"), Value::Error(CellError::Name), "{f}");
    }
    t.set("C2", "=1+");
    assert_eq!(t.get("C2"), Value::Error(CellError::Name));
}

impl T {
    fn iterative(max_iterations: u32, max_change: f64) -> T {
        let mut t = T::new();
        t.wb.calc.iterative = true;
        t.wb.calc.set_max_iterations(max_iterations);
        t.wb.calc.set_max_change(max_change);
        t
    }
}

#[test]
fn iterative_calculation_stops_at_maximum_iterations() {
    // A1 =A1+1 never settles: every recalculation adds Maximum Iterations.
    let mut t = T::iterative(100, 0.001);
    t.set("A1", "=A1+1");
    assert_eq!(t.num("A1"), 100.0);
    assert!(t.calc.circular.is_empty());
    // An edit outside the loop doesn't recalculate it.
    t.set("B1", "7");
    assert_eq!(t.num("A1"), 100.0);
    // Each recalculation starts from the value the cell shows.
    t.calc.recalc_all(&mut t.wb);
    assert_eq!(t.num("A1"), 200.0);
    t.wb.calc.set_max_iterations(5);
    t.calc.recalc_all(&mut t.wb);
    assert_eq!(t.num("A1"), 205.0);
    // Through a range that holds the formula itself.
    t.set("C1", "1");
    t.set("C2", "2");
    t.set("C3", "=SUM(C1:C3)");
    assert_eq!(t.num("C3"), 15.0);
    // Excel's largest Maximum Iterations.
    let mut t = T::iterative(32767, 0.001);
    t.set("A1", "=A1+1");
    assert_eq!(t.num("A1"), 32767.0);
}

#[test]
fn iterative_calculation_converges_within_maximum_change() {
    let mut t = T::iterative(100, 0.001);
    t.set("A1", "=(A2+10)/2");
    t.set("A2", "=A1");
    assert!((t.num("A1") - 10.0).abs() < 0.002, "{}", t.num("A1"));
    assert!((t.num("A2") - 10.0).abs() < 0.002, "{}", t.num("A2"));
    assert!(t.calc.circular.is_empty());
    // A loop fed by a constant, and a formula that reads the loop, follow a change.
    t.set("D1", "10");
    t.set("A1", "=(A2+D1)/2");
    t.set("E1", "=A1*2");
    t.set("D1", "30");
    assert!((t.num("A1") - 30.0).abs() < 0.002, "{}", t.num("A1"));
    assert!((t.num("E1") - 60.0).abs() < 0.004, "{}", t.num("E1"));
    // Already settled: recalculating changes it by less than Maximum Change.
    let a1 = t.num("A1");
    t.calc.recalc_all(&mut t.wb);
    assert!((t.num("A1") - a1).abs() < 0.001);
}

#[test]
fn iterative_calculation_stops_once_changes_are_below_maximum_change() {
    // A1 halves its distance to 10 each pass, from 5: 7.5, 8.75, 9.375, 9.6875, and A2 trails
    // one pass behind. Maximum Change 1 stops once neither moved by 1 or more.
    let mut t = T::iterative(100, 1.0);
    t.set("A1", "=(A2+10)/2");
    assert_eq!(t.num("A1"), 5.0);
    t.set("A2", "=A1");
    assert_eq!((t.num("A1"), t.num("A2")), (9.6875, 9.375));
    // Maximum Iterations 2 stops first.
    let mut t = T::iterative(2, 1.0);
    t.set("A1", "=(A2+10)/2");
    t.set("A2", "=A1");
    assert_eq!((t.num("A1"), t.num("A2")), (8.75, 7.5));
}

#[test]
fn iterative_calculation_of_text_and_errors() {
    let mut t = T::iterative(100, 0.001);
    t.set("A1", "=IF(ISTEXT(A1),A1&\"\",\"go\")");
    assert_eq!(t.get("A1"), Value::from("go"));
    t.set("B1", "=B1+1/0");
    assert_eq!(t.get("B1"), Value::Error(CellError::Div0));
}

/// `&`, CONCAT and TEXTJOIN turn a number into at most 15 significant digits, decimal unless that
/// would need 16 integer digits or more than 21 characters below 1.
#[test]
fn text_joins_convert_numbers_to_15_significant_digits() {
    let mut t = T::new();
    for (formula, text) in [
        ("=(1E15-0.5)&\"\"", "1E+15"),
        ("=(999999999999999)&\"\"", "999999999999999"),
        ("=1234567890123456&\"\"", "1.23456789012346E+15"),
        ("=(9.99999999999999E-9)&\"\"", "9.99999999999999E-09"),
        ("=CONCAT(1/3*1E-5)", "3.33333333333333E-06"),
        ("=TEXTJOIN(\",\",TRUE,1/3*1E-4,0.1+0.2)", "0.0000333333333333333,0.3"),
    ] {
        t.set("A1", formula);
        assert_eq!(t.get("A1"), Value::from(text), "{formula}");
    }
}

impl T {
    /// Sets a cell with a number format.
    fn set_formatted(&mut self, at: &str, input: &str, code: &str) {
        let style = self.wb.styles.intern(gridcraft_model::Style { num_fmt: gridcraft_model::NumFmt::new(code), ..Default::default() });
        let cell = if input.starts_with('=') {
            Cell { style, ..Cell::formula(Formula::new(input)) }
        } else {
            Cell { style, ..Cell::value(gridcraft_core::parse::parse_input(input, self.wb.date_system).value) }
        };
        self.wb.sheet_mut(0).unwrap().cells.set(c(at), cell);
        self.calc.cells_changed(&mut self.wb, &[(0, c(at))]);
    }
}

/// Excel with "Set precision as displayed" (`calcPr fullPrecision="0"`) stores a formula result as
/// the number its format shows, and the formulas that read the cell get that number: `=D10*0.05`
/// in a `#,##0` cell is 6872, not 6871.9, and what reads it is 6872 too. General, text, date and
/// fraction formats keep the full value. Without the option nothing is rounded.
#[test]
fn precision_as_displayed_stores_what_the_format_shows() {
    let build = |pad: bool| {
        let mut t = T::new();
        t.wb.calc.precision_as_displayed = pad;
        t.set("A1", "4925");
        t.set_formatted("B1", "=A1/12", "#,##0.00");
        t.set("C1", "=B1*12");
        t.set_formatted("D1", "=0.004/12*2+0.0035/12*10", "0.00%");
        t.set_formatted("E1", "=D1*A1", "0");
        t.set("F1", "=A1/7");
        t.set_formatted("G1", "=A1/7", "0.0;(0.0)");
        t.set_formatted("H1", "=-A1/7", "0.0;(0.0)");
        t.set_formatted("I1", "=A1/7", "@");
        t.set_formatted("J1", "=A1/7", "d/m/yyyy");
        t
    };
    let on = build(true);
    assert_eq!(on.get("B1"), Value::Number(410.42));
    // Read in the same pass, whichever formula is calculated first.
    assert_eq!(on.num("C1"), 410.42 * 12.0);
    assert_eq!(on.get("D1"), Value::Number(0.0036));
    assert_eq!(on.get("E1"), Value::Number(18.0));
    assert_eq!(on.num("F1"), 4925.0 / 7.0);
    assert_eq!((on.get("G1"), on.get("H1")), (Value::Number(703.6), Value::Number(-703.6)));
    assert_eq!((on.num("I1"), on.num("J1")), (4925.0 / 7.0, 4925.0 / 7.0));
    // A full recalculation gives the same, and an edit reaches the dependents rounded.
    let mut on = on;
    on.calc.recalc_all(&mut on.wb);
    assert_eq!((on.num("B1"), on.num("C1")), (410.42, 410.42 * 12.0));
    on.set("A1", "100");
    assert_eq!((on.num("B1"), on.num("C1"), on.num("E1")), (8.33, 8.33 * 12.0, 0.0));
    let off = build(false);
    assert_eq!((off.num("B1"), off.num("C1")), (4925.0 / 12.0, 4925.0));
    let d1 = 0.004 / 12.0 * 2.0 + 0.0035 / 12.0 * 10.0;
    assert_eq!(off.num("E1"), d1 * 4925.0);
}

/// A dynamic array rounds each element by the format of the cell it spills into.
#[test]
fn precision_as_displayed_rounds_spilled_cells_by_their_own_format() {
    let mut t = T::new();
    t.wb.calc.precision_as_displayed = true;
    let one = t.wb.styles.intern(gridcraft_model::Style { num_fmt: gridcraft_model::NumFmt::new("0.0"), ..Default::default() });
    let none = t.wb.styles.intern(gridcraft_model::Style { num_fmt: gridcraft_model::NumFmt::new("0"), ..Default::default() });
    {
        let sh = t.wb.sheet_mut(0).unwrap();
        sh.set_style(c("A2"), one);
        sh.set_style(c("A3"), none);
    }
    t.set_formatted("A1", "=SEQUENCE(3)/3*10", "0.00");
    assert_eq!((t.num("A1"), t.num("A2"), t.num("A3")), (3.33, 6.7, 10.0));
    t.set("B1", "=SUM(A1#)");
    assert_eq!(t.num("B1"), 3.33 + 6.7 + 10.0);
}
#[test]
fn circular_references_without_iterative_calculation() {
    let mut t = T::new();
    t.set("A1", "=A1+1");
    assert_eq!(t.get("A1"), Value::Error(CellError::Circ));
    assert_eq!(t.calc.circular, vec![(0, c("A1"))]);
    // Switched on, the loop is calculated from 0 rather than from the error.
    t.wb.calc.iterative = true;
    t.calc.recalc_all(&mut t.wb);
    assert_eq!(t.num("A1"), 100.0);
    assert!(t.calc.circular.is_empty());
    t.wb.calc.iterative = false;
    t.calc.recalc_all(&mut t.wb);
    assert_eq!(t.get("A1"), Value::Error(CellError::Circ));
}

/// The list of circular references keeps the loops that a recalculation of other cells does not
/// reach, and drops a loop once a constant is typed over one of its cells.
#[test]
fn circular_references_stay_listed_until_the_loop_is_removed() {
    let mut t = T::new();
    t.set("A1", "=A1+1");
    t.set("B1", "=B2");
    t.set("B2", "=B1");
    assert!(t.calc.circular.contains(&(0, c("A1"))), "{:?}", t.calc.circular);
    t.set("D4", "7");
    t.set("D5", "=D4*2");
    assert!(t.calc.circular.contains(&(0, c("A1"))), "{:?}", t.calc.circular);
    assert!(t.calc.circular.iter().any(|k| *k == (0, c("B1")) || *k == (0, c("B2"))), "{:?}", t.calc.circular);
    t.set("A1", "5");
    assert!(!t.calc.circular.contains(&(0, c("A1"))), "{:?}", t.calc.circular);
    assert!(t.calc.circular.iter().any(|k| *k == (0, c("B1")) || *k == (0, c("B2"))), "{:?}", t.calc.circular);
    t.set("B2", "3");
    assert!(t.calc.circular.is_empty(), "{:?}", t.calc.circular);
    // In manual calculation only the edited formulas are evaluated; a constant typed over the listed cell removes it.
    t.wb.calc.mode = gridcraft_model::CalcMode::Manual;
    t.set("C1", "=C1+1");
    assert_eq!(t.calc.circular, vec![(0, c("C1"))]);
    t.set("C1", "1");
    assert!(t.calc.circular.is_empty(), "{:?}", t.calc.circular);
}

#[test]
fn date_text_coerces_in_the_workbook_date_system() {
    for (sys, serial) in [(gridcraft_core::DateSystem::D1900, 1462.0), (gridcraft_core::DateSystem::D1904, 0.0)] {
        let mut t = T::new();
        t.wb.date_system = sys;
        t.set("A1", "'1/1/1904");
        t.set("B1", "=A1+0");
        t.set("C1", "=VALUE(A1)");
        t.set("D1", "=-A1");
        t.set("E1", "=DATEVALUE(A1)");
        t.set("F1", "=NUMBERVALUE(A1)");
        assert_eq!(t.get("A1"), Value::from("1/1/1904"));
        assert_eq!(t.num("B1"), serial, "{sys:?}");
        assert_eq!(t.num("C1"), serial, "{sys:?}");
        assert_eq!(t.num("D1"), -serial, "{sys:?}");
        assert_eq!(t.num("E1"), serial, "{sys:?}");
        assert_eq!(t.num("F1"), serial, "{sys:?}");
    }
}

/// Lookups compare numbers exactly while `=` and the criteria functions compare them at 15
/// significant digits. Every expectation was observed in Excel 365 with these fixtures
/// (`=0.1+0.2` is 0.30000000000000004, `=100+1E-14` is 100.00000000000001).
#[test]
fn lookups_compare_numbers_exactly() {
    let mut t = T::new();
    for (at, input) in [
        ("A1", "=0.1+0.2"),
        ("A2", "0.3"),
        ("A3", "=100+1E-14"),
        ("A4", "100"),
        ("A5", "=1E15+0.5"),
        ("A6", "1E15"),
        // Ascending 0.1, 0.3+e, 0.5 and the same descending.
        ("B1", "0.1"),
        ("B2", "=0.1+0.2"),
        ("B3", "0.5"),
        ("C1", "0.5"),
        ("C2", "=0.1+0.2"),
        ("C3", "0.1"),
        // 0.3 next to 0.3+e, ascending and descending.
        ("D1", "0.3"),
        ("D2", "=0.1+0.2"),
        ("D3", "0.7"),
        ("E1", "0.7"),
        ("E2", "=0.1+0.2"),
        ("E3", "0.3"),
        ("G1", "=0.1+0.2"),
        ("H1", "x"),
        ("G2", "row2"),
        // The bisection probes 0.3 first and must not run on into 0.3+e.
        ("J1", "0.1"),
        ("J2", "0.2"),
        ("J3", "0.3"),
        ("J4", "=0.1+0.2"),
        ("J5", "0.4"),
        ("K1", "a"),
        ("K2", "b"),
        ("K3", "c"),
        ("K4", "d"),
        ("K5", "e"),
    ] {
        t.set(at, input);
    }
    let e = 0.1 + 0.2;
    let n = Value::Number;
    let s = |x: &str| Value::from(x);
    let na = Value::Error(CellError::NA);
    let cases: Vec<(&str, Value)> = vec![
        // `=` and friends stay at 15 digits.
        ("=A1=A2", Value::Bool(true)),
        ("=A3=A4", Value::Bool(true)),
        ("=A5=A6", Value::Bool(true)),
        ("=SWITCH(A1,0.3,\"hit\",\"miss\")", s("hit")),
        // Exact match.
        ("=MATCH(A1,A2:A2,0)", na.clone()),
        ("=MATCH(A2,A1:A1,0)", na.clone()),
        ("=VLOOKUP(A1,A2:A2,1,FALSE)", na.clone()),
        ("=HLOOKUP(A1,A2,1,FALSE)", na.clone()),
        ("=HLOOKUP(0.3,G1:H2,2,FALSE)", na.clone()),
        ("=XLOOKUP(A1,A2:A2,A2:A2,\"nf\")", s("nf")),
        ("=XMATCH(A1,A2:A2)", na.clone()),
        ("=MATCH(0.1+0.2,{0.3},0)", na.clone()),
        ("=MATCH(0.3,A1:A2,0)", n(2.0)),
        ("=MATCH(A1,A1:A2,0)", n(1.0)),
        ("=MATCH(0.3,INDEX(A1:A2,0),0)", n(2.0)),
        ("=MATCH(100,A3:A3,0)", na.clone()),
        ("=MATCH(1E15,A5:A5,0)", na.clone()),
        ("=XLOOKUP(0.3,A1:A2,{1;2},\"nf\",0,-1)", n(2.0)),
        ("=XMATCH(A1,A1:A2,0,-1)", n(1.0)),
        // Approximate match against a single entry.
        ("=MATCH(0.3,A1:A1,1)", na.clone()),
        ("=MATCH(0.3,A1:A1,-1)", n(1.0)),
        ("=LOOKUP(0.3,A1:A1)", na.clone()),
        ("=LOOKUP(0.3,A1:A1,G2)", na.clone()),
        ("=VLOOKUP(0.3,A1:A1,1,TRUE)", na.clone()),
        ("=HLOOKUP(0.3,G1:H2,2,TRUE)", na.clone()),
        ("=XLOOKUP(0.3,A1:A1,A1:A1,\"nf\",-1)", s("nf")),
        ("=XLOOKUP(0.3,A1:A1,A1:A1,\"nf\",1)", n(e)),
        ("=XMATCH(0.3,A1:A1,-1)", na.clone()),
        ("=XMATCH(0.3,A1:A1,1)", n(1.0)),
        ("=MATCH(100,A3:A3,1)", na.clone()),
        ("=MATCH(A3,A4:A4,1)", n(1.0)),
        // Approximate match in sorted lists.
        ("=MATCH(0.3,B1:B3,1)", n(1.0)),
        ("=MATCH(A1,B1:B3,1)", n(2.0)),
        ("=MATCH(0.3,C1:C3,-1)", n(2.0)),
        ("=MATCH(0.3,D1:D3,1)", n(1.0)),
        ("=MATCH(A1,D1:D3,1)", n(2.0)),
        ("=MATCH(0.3,E1:E3,-1)", n(3.0)),
        ("=MATCH(A1,E1:E3,-1)", n(2.0)),
        ("=MATCH(0.3,J1:J5,1)", n(3.0)),
        ("=MATCH(A1,J1:J5,1)", n(4.0)),
        ("=MATCH(0.3,J1:J5,0)", n(3.0)),
        ("=MATCH(A1,J1:J5,0)", n(4.0)),
        ("=VLOOKUP(0.3,J1:K5,2,TRUE)", s("c")),
        ("=VLOOKUP(A1,J1:K5,2,TRUE)", s("d")),
        ("=LOOKUP(0.3,J1:J5,K1:K5)", s("c")),
        ("=LOOKUP(A1,J1:J5,K1:K5)", s("d")),
        // XLOOKUP / XMATCH match and search modes.
        ("=XLOOKUP(0.3,B1:B3,B1:B3,\"nf\",0,2)", s("nf")),
        ("=XLOOKUP(0.3,B1:B3,B1:B3,\"nf\",-1,2)", n(0.1)),
        ("=XLOOKUP(0.3,B1:B3,B1:B3,\"nf\",1,2)", n(e)),
        ("=XMATCH(0.3,B1:B3,-1,2)", n(1.0)),
        ("=XMATCH(0.3,B1:B3,1,2)", n(2.0)),
        ("=XMATCH(0.3,C1:C3,1,-2)", n(2.0)),
        ("=XMATCH(0.3,C1:C3,-1,-2)", n(3.0)),
        ("=XMATCH(0.3,C1:C3,0,-2)", na.clone()),
        ("=XMATCH(0.3,J1:J5,0,2)", n(3.0)),
        ("=XMATCH(A1,J1:J5,0,2)", n(4.0)),
        ("=XMATCH(0.3,J1:J5,1,2)", n(3.0)),
        ("=XMATCH(0.3,J1:J5,-1)", n(3.0)),
        ("=XMATCH(0.3,J1:J5,1)", n(3.0)),
        ("=XMATCH(A1,J1:J5,-1)", n(4.0)),
        ("=XMATCH(0.3,B1:B3,1)", n(2.0)),
        ("=XMATCH(0.3,B1:B3,-1)", n(1.0)),
        ("=XMATCH(0.3,B1:B3,0,-1)", na.clone()),
        ("=XMATCH(0.3,D1:D3,1,-1)", n(1.0)),
        // The criteria functions keep 15 digits.
        ("=COUNTIF(A1:A1,0.3)", n(1.0)),
        ("=COUNTIF(A1:A1,\"<0.3\")", n(0.0)),
        ("=COUNTIF(A1:A1,\">0.3\")", n(0.0)),
        ("=COUNTIF(A2:A2,A1)", n(1.0)),
        ("=COUNTIFS(A1:A1,0.3)", n(1.0)),
        ("=SUMIF(A1:A1,0.3)", n(e)),
        ("=SUMIFS(A1:A1,A1:A1,0.3)", n(e)),
        ("=AVERAGEIF(A1:A1,0.3)", n(e)),
        ("=MAXIFS(A1:A1,A1:A1,0.3)", n(e)),
        ("=COUNTIF(A3:A3,\">100\")", n(0.0)),
        ("=COUNTIF(J1:J5,0.3)", n(2.0)),
        ("=ROWS(FILTER(A1:A2,A1:A2=0.3))", n(2.0)),
        ("=MATCH(TRUE,A1:A2=0.3,0)", n(1.0)),
    ];
    let mut wrong = Vec::new();
    for (formula, expected) in cases {
        let got = crate::evaluate(&t.wb, 0, c("Z1"), formula);
        if got != expected {
            wrong.push(format!("{formula}: got {got:?}, Excel {expected:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn lambda_helpers_check_shapes_and_parameters() {
    let mut t = T::new();
    let calc = Value::Error(CellError::Calc);
    // A LAMBDA returning several values can't fill one cell: the whole result is #CALC!.
    t.set("A1", "=MAP({1,2},LAMBDA(x,{1,2}))");
    assert_eq!((t.get("A1"), t.get("B1")), (calc.clone(), Value::Empty));
    t.set("A2", "=BYROW({1,2;3,4},LAMBDA(r,r))");
    assert_eq!((t.get("A2"), t.get("A3")), (calc.clone(), Value::Empty));
    t.set("A4", "=MAKEARRAY(1,2,LAMBDA(r,c,{1,2}))");
    assert_eq!(t.get("A4"), calc.clone());
    t.set("D1", "=SCAN(0,{1,2},LAMBDA(a,b,{1,2}))");
    assert_eq!((t.get("D1"), t.get("E1")), (calc, Value::Empty));
    // One parameter per array (MAP) or exactly one (BYROW/BYCOL).
    t.set("A5", "=MAP({1,2},LAMBDA(x,y,x))");
    assert_eq!(t.get("A5"), Value::Error(CellError::Value));
    t.set("A6", "=BYCOL({1,2},LAMBDA(c,d,SUM(c)))");
    assert_eq!(t.get("A6"), Value::Error(CellError::Value));
    // A single value in an array is fine.
    t.set("A7", "=MAP({1,2},LAMBDA(x,SEQUENCE(1)*x))");
    assert_eq!(t.num("B7"), 2.0);
}

#[test]
fn lambda_calls_spend_one_work_budget_per_cell() {
    // #2382: lambda nesting multiplies invocations, and the budget meters every one of them.
    // Exhaustion itself is tested on a mock host in `eval::fuel_tests` (burning the real 16M
    // budget in a full recalc needs tens of millions of calls, far too slow for a unit test);
    // here the same nested shape runs inside it: 6 × 9 ≈ 59k scalar REDUCE invocations.
    let mut t = T::new();
    t.set(
        "A1",
        "=LET(s,SEQUENCE(9),REDUCE(0,s,LAMBDA(a,v,REDUCE(0,s,LAMBDA(a,v,REDUCE(0,s,LAMBDA(a,v,REDUCE(0,s,LAMBDA(a,v,REDUCE(0,s,LAMBDA(a,v,a+v)))))))))))",
    );
    // The bodies are the same inner reduce, so every level sums to 45 while the invocation
    // count multiplies by 9 per level (9, 81, 729, 6561, 59049 calls).
    assert_eq!(t.num("A1"), 45.0);
    t.set("A2", "=REDUCE(0,SEQUENCE(4000),LAMBDA(a,v,a+v))");
    assert_eq!(t.num("A2"), 4000.0 * 4001.0 / 2.0);
}

#[test]
fn lifted_lookups_stop_past_their_work_budget() {
    // Security: each needle searched the whole lookup vector, so this one cell ran for hours
    // (about 1.1e12 compares) and hung opening the file that held it. It is #NUM! at once now.
    let mut t = T::new();
    t.set("A1", "=ROWS(XMATCH(SEQUENCE(1048576),-SEQUENCE(1048576)))");
    assert_eq!(t.get("A1"), Value::Error(CellError::Num));
    // Ordinary lifted lookups are unaffected.
    for (i, k) in [10, 20, 30, 40, 50].into_iter().enumerate() {
        t.set(&format!("B{}", i + 1), &k.to_string());
        t.set(&format!("C{}", i + 1), &(i + 1).to_string());
    }
    t.set("D1", "=SUM(XMATCH({30;50;10},B1:B5))");
    t.set("D2", "=SUM(XLOOKUP({20;40},B1:B5,C1:C5))");
    t.set("D3", "=SUM(VLOOKUP({30,10},B1:C5,2,FALSE))");
    t.set("D4", "=SUM(MATCH({25,50},B1:B5))");
    assert_eq!([t.num("D1"), t.num("D2"), t.num("D3"), t.num("D4")], [9.0, 6.0, 4.0, 7.0]);
}

#[test]
fn accounting_negative_text_coerces() {
    let mut t = T::new();
    t.set("A1", "'$(1,234)");
    t.set("B1", "=A1+0");
    t.set("C1", "=VALUE(A1)");
    t.set("D1", "=--\"$ (5)\"");
    t.set("E1", "=\"(5)%\"*100");
    t.set("F1", "=\"(-5)\"+0");
    t.set("G1", "$(1,234)");
    assert_eq!((t.num("B1"), t.num("C1"), t.num("D1"), t.num("E1")), (-1234.0, -1234.0, -5.0, -5.0));
    assert_eq!(t.get("F1"), Value::Error(CellError::Value));
    assert_eq!(t.num("G1"), -1234.0);
}

#[test]
fn operators() {
    let mut t = T::new();
    t.set("A1", "=\"a\"&1&TRUE");
    assert_eq!(t.get("A1"), Value::from("a1TRUE"));
    t.set("A2", "=-2^2");
    assert_eq!(t.num("A2"), 4.0);
    t.set("A3", "=50%");
    assert_eq!(t.num("A3"), 0.5);
    t.set("A4", "=\"abc\"=\"ABC\"");
    assert_eq!(t.get("A4"), Value::Bool(true));
    t.set("A5", "=\"5\"+1");
    assert_eq!(t.num("A5"), 6.0);
    t.set("A6", "=\"x\"+1");
    assert_eq!(t.get("A6"), Value::Error(CellError::Value));
    t.set("A7", "=B99");
    assert_eq!(t.num("A7"), 0.0);
}

#[test]
fn blocked_spill_reads_as_spill_error() {
    // Calculated in the same pass, a formula over a blocked spill read the array that couldn't
    // spill.
    let mut t = T::new();
    let s = t.wb.sheet_mut(0).unwrap();
    for a in ["A1", "B1", "C1", "A2", "C2", "A3", "B3", "C3"] {
        s.cells.set(c(a), Cell::value(Value::Number(1.0)));
    }
    s.cells.set(c("B2"), Cell::formula(Formula::new("=SEQUENCE(2,2,9)")));
    s.cells.set(c("E1"), Cell::formula(Formula::new("=SUM(A1:C3)")));
    t.calc.recalc_all(&mut t.wb);
    assert_eq!(t.get("B2"), Value::Error(CellError::Spill));
    assert_eq!(t.get("E1"), Value::Error(CellError::Spill));
    assert_eq!(t.num("C3"), 1.0);
}

#[test]
fn blocked_spill_read_through_offset() {
    // The reader's reference is only known while evaluating, so it isn't in the dependency graph.
    let mut t = T::new();
    t.set("E4", "5");
    t.set("E8", "=SUM(OFFSET(E2,0,0,2,2))");
    t.set("E3", "=SEQUENCE(2,2,3)");
    t.calc.recalc_all(&mut t.wb);
    assert_eq!(t.get("E3"), Value::Error(CellError::Spill));
    assert_eq!(t.get("E8"), Value::Error(CellError::Spill));
}

#[test]
fn spill_into_the_old_area_of_a_blocked_neighbour() {
    // C7's array becomes blocked by C8, whose array then takes over C7's old area.
    let mut t = T::new();
    t.set("C7", "=SEQUENCE(2,2)");
    t.set("C8", "=SEQUENCE(2,2)");
    assert_eq!(t.get("C7"), Value::Error(CellError::Spill));
    assert_eq!([t.num("C8"), t.num("D8"), t.num("C9"), t.num("D9")], [1.0, 2.0, 3.0, 4.0]);
}

#[test]
fn a_full_recalc_keeps_a_spill_from_an_array_that_grew_into_it() {
    // Both arrays spill; in manual calculation F13 then grows over F14:G14, which C14's array
    // fills. A full recalculation gives what an automatic one would: C14 keeps its cells and F13
    // is #SPILL!, although F13 comes first in reading order.
    let mut t = T::new();
    t.set("J1", "1");
    t.set("C14", "=SEQUENCE(1,7)");
    t.set("F13", "=SEQUENCE(J1,2)");
    assert_eq!([t.num("F13"), t.num("G13")], [1.0, 2.0]);
    t.wb.calc.mode = gridcraft_model::CalcMode::Manual;
    t.set("J1", "5");
    t.calc.recalc_all(&mut t.wb);
    assert_eq!(t.get("F13"), Value::Error(CellError::Spill));
    assert_eq!([t.num("C14"), t.num("F14"), t.num("G14"), t.num("I14")], [1.0, 4.0, 5.0, 7.0]);
}

#[test]
fn a_full_recalc_lays_out_arrays_as_an_automatic_one_when_one_shrinks_for_another() {
    // C1 grows into C3, which A3's array fills, and A3 grows into E3, which E1's array leaves.
    // Automatic recalculation lays them out in reading order with each former area still filled:
    // C1 is #SPILL! and A3 takes A3:E3. A full recalculation after the same edit in manual
    // calculation gives the same sheet.
    let build = |manual: bool| {
        let mut t = T::new();
        t.set("J1", "2");
        t.set("C1", "=SEQUENCE(J1)");
        t.set("A3", "=SEQUENCE(1,J1+1)");
        t.set("E1", "=SEQUENCE(5-J1)");
        assert_eq!([t.num("C2"), t.num("C3"), t.num("E3")], [2.0, 3.0, 3.0]);
        if manual {
            t.wb.calc.mode = gridcraft_model::CalcMode::Manual;
        }
        t.set("J1", "4");
        if manual {
            t.calc.recalc_all(&mut t.wb);
        }
        t
    };
    let (automatic, full) = (build(false), build(true));
    assert_eq!(automatic.get("C1"), Value::Error(CellError::Spill));
    assert_eq!([automatic.num("A3"), automatic.num("C3"), automatic.num("E3")], [1.0, 3.0, 5.0]);
    for cell in ["A1", "C1", "C2", "C3", "C4", "E1", "E2", "A3", "B3", "C3", "D3", "E3"] {
        assert_eq!(full.get(cell), automatic.get(cell), "{cell}");
    }
}

#[test]
fn formulas_reading_an_array_that_loses_a_spill_conflict_read_spill_errors() {
    // Two arrays of one recalculation want the same empty cell: the one laid out second is
    // #SPILL!, and the formulas that read it in that pass (at its anchor, through `A2#`, or over
    // the cells it would have spilled into) kept its values.
    let mut t = T::new();
    t.set("B1", "=SEQUENCE(3)");
    t.set("A2", "=SEQUENCE(1,3)");
    t.set("D2", "=A2*10");
    t.set("E2", "=C2");
    t.set("F2", "=SUM(A2#)");
    t.set("G2", "=SUM(C2:C3)");
    // Both arrays recalculated together: B1 is laid out first and takes B2.
    t.calc.recalc_all(&mut t.wb);
    let spill = Value::Error(CellError::Spill);
    assert_eq!((t.num("B2"), t.get("A2"), t.get("D2")), (2.0, spill.clone(), spill));
    assert_eq!((t.get("C2"), t.num("E2"), t.get("F2"), t.num("G2")), (Value::Empty, 0.0, Value::Error(CellError::Ref), 0.0));
}

#[test]
fn arrays_do_not_spill_in_tables() {
    // Excel: spilled array formulas aren't supported in tables.
    let mut t = T::new();
    t.wb.sheet_mut(0).unwrap().tables.push(gridcraft_model::Table {
        id: 1,
        name: "Table1".into(),
        xlsx_name: None,
        range: gridcraft_core::RangeRef::parse("B3:C6").unwrap(),
        header_row: true,
        totals_row: false,
        columns: vec![],
        style: String::new(),
        banded_rows: false,
        banded_cols: false,
        first_col: false,
        last_col: false,
        filter_button: false,
        filter: vec![],
        table_type: None,
        connection_id: None,
        uid: Default::default(),
        query_table: None,
    });
    t.set("C4", "=SEQUENCE(2)");
    t.set("E1", "=SEQUENCE(4)");
    t.set("H1", "=SUM(C4:C5)");
    assert_eq!(t.get("C4"), Value::Error(CellError::Spill));
    assert_eq!(t.get("C5"), Value::Empty);
    assert_eq!(t.get("H1"), Value::Error(CellError::Spill));
    assert_eq!(t.num("E4"), 4.0);
}

#[test]
fn one_value_array_in_a_table_is_not_a_spill() {
    // Excel shows a one-value dynamic-array result in a table column; two or more is #SPILL! (#2335).
    let table = |range: &str| gridcraft_model::Table {
        id: 1,
        uid: Default::default(),
        name: "Table1".into(),
        xlsx_name: None,
        range: gridcraft_core::RangeRef::parse(range).unwrap(),
        header_row: true,
        totals_row: false,
        columns: vec![],
        style: String::new(),
        banded_rows: false,
        banded_cols: false,
        first_col: false,
        last_col: false,
        filter_button: false,
        filter: vec![],
        table_type: None,
        connection_id: None,
        query_table: None,
    };
    let mut t = T::new();
    t.wb.sheet_mut(0).unwrap().tables.push(table("B3:C6"));
    t.set("A1", "7");
    t.set("A2", "8");
    t.set("C4", "=FILTER(A1:A2,A1:A2>7)");
    t.set("C5", "=FILTER(A1:A2,A1:A2>0)");
    t.set("H4", "=FILTER(A1:A2,A1:A2>7)");
    t.set("D4", "=ROWS(C4#)");
    assert_eq!((t.num("C4"), t.num("H4"), t.num("D4")), (8.0, 8.0, 1.0));
    assert_eq!(t.get("C5"), Value::Error(CellError::Spill));
    // Recalculating again keeps the one-value result.
    t.calc.recalc_all(&mut t.wb);
    assert_eq!(t.num("C4"), 8.0);
    assert_eq!(t.num("D4"), 1.0);
}

#[test]
fn ifs_and_lazy() {
    let mut t = T::new();
    t.set("A1", "5");
    t.set("B1", "=IF(A1>3,\"big\",1/0)");
    assert_eq!(t.get("B1"), Value::from("big"));
    t.set("B2", "=IFERROR(1/0,\"oops\")");
    assert_eq!(t.get("B2"), Value::from("oops"));
    t.set("B3", "=CHOOSE(2,\"a\",\"b\",\"c\")");
    assert_eq!(t.get("B3"), Value::from("b"));
    t.set("B4", "=SWITCH(A1,1,\"one\",5,\"five\",\"other\")");
    assert_eq!(t.get("B4"), Value::from("five"));
}

#[test]
fn choose_with_an_array_index() {
    let mut t = T::new();
    for (i, (k, v)) in [(1, 10), (2, 20), (3, 30)].iter().enumerate() {
        t.set(&format!("A{}", i + 1), &k.to_string());
        t.set(&format!("B{}", i + 1), &v.to_string());
    }
    t.set("D1", "=CHOOSE({1,2},\"a\",\"b\")");
    assert_eq!(t.get("D1"), Value::from("a"));
    assert_eq!(t.get("E1"), Value::from("b"));
    // The usual "look left" idiom: a two-column array from two ranges.
    t.set("D3", "=VLOOKUP(20,CHOOSE({1,2},B1:B3,A1:A3),2,FALSE)");
    assert_eq!(t.num("D3"), 2.0);
    t.set("D4", "=SUM(CHOOSE({1,2},A1:A3,B1:B3))");
    assert_eq!(t.num("D4"), 66.0);
    t.set("D5", "=CHOOSE(2,A1:A3,B1:B3)");
    assert_eq!(t.num("D7"), 30.0);
}

#[test]
fn references_functions() {
    let mut t = T::new();
    for (i, v) in [10, 20, 30, 40].iter().enumerate() {
        t.set(&format!("A{}", i + 1), &v.to_string());
    }
    t.set("B1", "=ROW(A3)");
    assert_eq!(t.num("B1"), 3.0);
    t.set("B2", "=ROWS(A1:A4)*COLUMNS(A1:C1)");
    assert_eq!(t.num("B2"), 12.0);
    t.set("B3", "=SUM(OFFSET(A1,1,0,2,1))");
    assert_eq!(t.num("B3"), 50.0);
    t.set("B4", "=INDIRECT(\"A\"&4)");
    assert_eq!(t.num("B4"), 40.0);
    // With a1 = FALSE the text must be R1C1: A1-style text is #REF!, not read as A1.
    t.set("C1", "=INDIRECT(\"R3C1\",FALSE)");
    assert_eq!(t.num("C1"), 30.0);
    t.set("C2", "=INDIRECT(\"A3\",FALSE)");
    assert_eq!(t.get("C2"), Value::Error(CellError::Ref));
    // Defined names don't depend on the reference style.
    t.wb.names.push(gridcraft_model::DefinedName {
        name: "Third".into(),
        scope: None,
        formula: "Sheet1!$A$3".into(),
        comment: String::new(),
        hidden: false,
        uid: Default::default(),
        legacy_grid: false,
    });
    t.calc.rebuild(&t.wb);
    t.set("C3", "=INDIRECT(\"Third\",FALSE)");
    assert_eq!(t.num("C3"), 30.0);
    t.set("B5", "=SUM(A1:INDEX(A1:A4,3))");
    assert_eq!(t.num("B5"), 60.0);
    t.set("B6", "=SUM(A:A)");
    assert_eq!(t.num("B6"), 100.0);
    t.set("A2", "25");
    assert_eq!(t.num("B3"), 55.0);
    assert_eq!(t.num("B6"), 105.0);
}

#[test]
fn indirect_r1c1_out_of_bounds() {
    for reference in ["R[9223372036854775807]C", "RC[9223372036854775807]", "R[4294967296]C", "R[4294967291]C", "R[2000000]C", "RC[20000]"] {
        let mut t = T::new();
        t.set("D5", &format!("=ROW(INDIRECT(\"{reference}\",FALSE))"));
        assert_eq!(t.get("D5"), Value::Error(CellError::Ref), "{reference}");
    }
}

#[test]
fn indirect_r1c1_past_the_sheet_does_not_fall_back_to_a1() {
    let mut t = T::new();
    t.set("RC16385", "78");
    for reference in ["RC16385", "rc16385", "RC1:RC16385"] {
        t.set("D5", &format!("=INDIRECT(\"{reference}\",FALSE)"));
        assert_eq!(t.get("D5"), Value::Error(CellError::Ref), "{reference}");
    }
}

#[test]
fn indirect_r1c1_valid_references() {
    let mut t = T::new();
    t.set("E6", "11");
    t.set("A1", "22");
    t.set("D4", "33");
    for (reference, expected) in [("R[1]C[1]", 11.0), ("R1C1", 22.0), ("R[-1]C", 33.0)] {
        t.set("D5", &format!("=INDIRECT(\"{reference}\",FALSE)"));
        assert_eq!(t.num("D5"), expected, "{reference}");
    }
}

/// Excel 365: R1C1 offsets wrap around the sheet's edges, `R2`, `C2`, `C`, `R1:R2` are whole rows
/// and columns, an empty a1 argument means R1C1, and a bad a1 argument is an error.
#[test]
fn indirect_r1c1_wraps_and_takes_whole_rows_and_columns() {
    let mut t = T::new();
    t.set("F1048576", "42");
    t.set("B1", "2");
    t.set("B2", "5");
    t.set("C2", "11");
    t.set("D3", "100");
    t.set("F6", "=INDIRECT(\"R[-6]C\",FALSE)");
    t.set("A1048576", "=INDIRECT(\"R[1]C[1]\",FALSE)");
    t.set("H5", "=INDIRECT(\"R2C2\",)");
    t.set("H6", "=SUM(INDIRECT(\"C2\",FALSE))");
    t.set("H7", "=SUM(INDIRECT(\"R2\",FALSE))");
    t.set("H8", "=SUM(INDIRECT(\"C2:C3\",FALSE))");
    t.set("H9", "=SUM(INDIRECT(\"R1:R2\",FALSE))");
    t.set("D10", "=COLUMN(INDIRECT(\"C\",FALSE))+ROWS(INDIRECT(\"C\",FALSE))");
    t.set("A11", "=SUM(INDIRECT(\"C[1]\",FALSE))");
    t.set("H12", "=INDIRECT(\"R1C1\",\"no\")");
    t.set("H13", "=INDIRECT(\"R1C1\",1/0)");
    assert_eq!(t.num("F6"), 42.0);
    assert_eq!(t.num("A1048576"), 2.0);
    assert_eq!(t.num("H5"), 5.0);
    assert_eq!(t.num("H6"), 7.0);
    assert_eq!(t.num("H7"), 16.0);
    assert_eq!(t.num("H8"), 18.0);
    assert_eq!(t.num("H9"), 18.0);
    assert_eq!(t.num("D10"), 4.0 + 1_048_576.0);
    assert_eq!(t.num("A11"), 7.0);
    assert_eq!(t.get("H12"), Value::Error(CellError::Value));
    assert_eq!(t.get("H13"), Value::Error(CellError::Div0));
    t.set("H14", "=INDIRECT(\"R[-9223372036854775808]C\",FALSE)");
    t.set("H15", "=INDIRECT(\"RC[9223372036854775807]\",FALSE)");
    t.set("H16", "=INDIRECT(\"B2\",TRUE)");
    t.set("H17", "=INDIRECT(\"XFE1\",TRUE)");
    assert_eq!(t.get("H14"), Value::Error(CellError::Ref));
    assert_eq!(t.get("H15"), Value::Error(CellError::Ref));
    assert_eq!(t.get("H16"), Value::Number(5.0));
    assert_eq!(t.get("H17"), Value::Error(CellError::Ref));
}

/// Excel 365: an OFFSET height or width between 0 and 1 is one cell, larger fractions truncate.
#[test]
fn offset_fractional_sizes_below_one_are_one_cell() {
    let mut t = T::new();
    for (at, v) in [("B2", "1"), ("B3", "2"), ("C2", "10"), ("C3", "20")] {
        t.set(at, v);
    }
    t.set("E1", "=SUM(OFFSET(A1,1,1,2,0.9))");
    t.set("E2", "=SUM(OFFSET(A1,1,1,2,1.9))");
    t.set("E3", "=SUM(OFFSET(A1,1,1,0.5,2))");
    t.set("E4", "=SUM(OFFSET(A1,1,1,2,0))");
    t.set("E5", "=SUM(OFFSET(A1,1,1,-0.5,2))");
    t.set("E6", "=SUM(OFFSET(A1,1,1,2,-0.5))");
    assert_eq!(t.num("E1"), 3.0);
    assert_eq!(t.num("E2"), 3.0);
    assert_eq!(t.num("E3"), 11.0);
    assert_eq!(t.get("E4"), Value::Error(CellError::Ref));
    assert_eq!(t.get("E5"), Value::Error(CellError::Ref));
    assert_eq!(t.get("E6"), Value::Error(CellError::Ref));
}

/// An array is one area: INDEX of it with another area number is #REF! (Excel 365).
#[test]
fn index_of_an_array_takes_area_one_only() {
    let mut t = T::new();
    t.set("A1", "=INDEX({1,2,3},1,2,1)");
    t.set("A2", "=INDEX({1,2,3},1,0,2)");
    t.set("A3", "=INDEX(5,1,1,2)");
    t.set("B1", "=INDEX({1,2,3},{1;1},0,2)");
    t.set("C1", "=INDEX({1,2,3},{1;1},0,1)");
    assert_eq!(t.num("A1"), 2.0);
    assert_eq!(t.get("A2"), Value::Error(CellError::Ref));
    assert_eq!(t.get("A3"), Value::Error(CellError::Ref));
    for at in ["B1", "B2"] {
        assert_eq!(t.get(at), Value::Error(CellError::Ref));
    }
    for at in ["C1", "C2"] {
        assert_eq!(t.get(at), Value::Error(CellError::Calc));
    }
}

#[test]
fn relative_names() {
    let mut t = T::new();
    // As files store them: relative to A1. `Left` is the cell to the left, `Above3` the three
    // cells above, `Mixed` column A of the same row.
    for (name, formula) in [("Left", "Sheet1!XFD1"), ("Above3", "Sheet1!A1048574:A1048576"), ("Mixed", "Sheet1!$A1")] {
        t.wb.names.push(gridcraft_model::DefinedName {
            name: name.into(),
            scope: None,
            formula: formula.into(),
            comment: String::new(),
            hidden: false,
            uid: Default::default(),
            legacy_grid: false,
        });
    }
    t.calc.rebuild(&t.wb);
    for r in 1..=5 {
        t.set(&format!("A{r}"), &(r * 10).to_string());
    }
    t.set("B2", "=Left");
    assert_eq!(t.num("B2"), 20.0);
    t.set("B4", "=Left+Mixed");
    assert_eq!(t.num("B4"), 80.0);
    t.set("A6", "=SUM(Above3)");
    assert_eq!(t.num("A6"), 120.0);
}

#[test]
fn legacy_grid_names_wrap_on_the_biff8_grid() {
    // An `.xls` name keeps its residue on Compatibility Mode's 65,536 × 256 grid: `Attend` is six
    // rows up (A65531 seen from A1), `Left` one column left (IV1), `Ahead` 200 columns right.
    let mut t = T::new();
    for (name, formula, legacy_grid) in [
        ("Attend", "Sheet1!A65531", true),
        ("Left", "Sheet1!IV1", true),
        ("Ahead", "Sheet1!GS1", true),
        ("Pinned", "Sheet1!$C65531", true),
        ("Modern", "Sheet1!A65531", false),
    ] {
        t.wb.names.push(gridcraft_model::DefinedName {
            name: name.into(),
            scope: None,
            formula: formula.into(),
            comment: String::new(),
            hidden: false,
            uid: Default::default(),
            legacy_grid,
        });
    }
    t.calc.rebuild(&t.wb);
    // Six up from F21 is F15; on the big grid the residue would read F65551.
    t.set("F15", "15");
    t.set("F65551", "65551");
    t.set("F21", "=Attend");
    assert_eq!(t.num("F21"), 15.0);
    // One left from B22 is A22; on the big grid IV1 would be 255 columns right, IW22.
    t.set("A22", "22");
    t.set("IW22", "257");
    t.set("B22", "=Left");
    assert_eq!(t.num("B22"), 22.0);
    // From column A, one left wraps to IV, the legacy grid's last column, not XFD.
    t.set("IV5", "256");
    t.set("XFD5", "16384");
    t.set("A5", "=Left");
    assert_eq!(t.num("A5"), 256.0);
    // 200 right from CW (column 101) wraps past IV to AS; on the big grid it would be KO.
    t.set("AS7", "45");
    t.set("KO7", "301");
    t.set("CW7", "=Ahead");
    assert_eq!(t.num("CW7"), 45.0);
    // A caller past the legacy grid still folds its relative targets into it: six up from row
    // 100,000 is row 99,994, which is row 34,458 modulo 65,536.
    t.set("C34458", "34458");
    t.set("C99994", "99994");
    t.set("C100000", "=Attend");
    assert_eq!(t.num("C100000"), 34458.0);
    // A `$` column stays put while the relative row wraps: six up from H9 is row 3, column C.
    t.set("C3", "3");
    t.set("C65539", "65539");
    t.set("H9", "=Pinned");
    assert_eq!(t.num("H9"), 3.0);
    // An ordinary name with the same text wraps on the big grid.
    t.set("F27", "=Modern");
    assert_eq!(t.num("F27"), 0.0);
    t.set("F21", "=Modern");
    assert_eq!(t.num("F21"), 65551.0);
}

#[test]
fn spills() {
    let mut t = T::new();
    t.set("A1", "=SEQUENCE(3)");
    assert_eq!(t.num("A1"), 1.0);
    assert_eq!(t.num("A3"), 3.0);
    t.set("B1", "=SUM(A1:A3)");
    assert_eq!(t.num("B1"), 6.0);
    t.set("A2", "x");
    assert_eq!(t.get("A1"), Value::Error(CellError::Spill));
    t.set("A2", "");
    assert_eq!(t.num("A3"), 3.0);
    t.set("C1", "={1,2;3,4}*10");
    assert_eq!(t.num("D2"), 40.0);
}

#[test]
fn an_anchor_given_a_formula_that_reads_its_old_spill_area_sees_it_empty() {
    // The new formula was evaluated while the old array was still laid out, and only the
    // anchor's dependents were evaluated again once it was gone.
    let mut t = T::new();
    t.set("A1", "=SEQUENCE(3)");
    assert_eq!(t.num("A3"), 3.0);
    t.set("A1", "=SUM(A2:A3)+1");
    assert_eq!((t.num("A1"), t.get("A3")), (1.0, Value::Empty));
    // Still an array, now spilling elsewhere: it read A2 as 2 and spilled three columns.
    t.set("A1", "=SEQUENCE(3)");
    t.set("A1", "=SEQUENCE(1,A2+1)");
    assert_eq!((t.num("A1"), t.get("B1"), t.get("A2")), (1.0, Value::Empty, Value::Empty));
    // A smaller array inside the old area: it read A3 as 3 and spilled over A1:A2.
    t.set("A1", "=SEQUENCE(3)");
    t.set("A1", "=SEQUENCE(MAX(1,A3-1))");
    assert_eq!((t.num("A1"), t.get("A2"), t.get("A3")), (1.0, Value::Empty, Value::Empty));
}

#[test]
fn references_keep_their_size_past_the_used_range() {
    let mut t = T::new();
    t.set("A1", "5");
    t.set("A2", "6");
    t.set("C1", "=ROWS(A1:A10*1)");
    t.set("C2", "=SUMPRODUCT(--(A1:A10=\"\"))");
    t.set("C3", "=COUNTBLANK(A1:A10)");
    t.set("C4", "=COUNTIF(A1:A10,\"\")");
    t.set("C5", "=COLUMNS(TRANSPOSE(A1:A10))");
    for (at, want) in [("C1", 10.0), ("C2", 8.0), ("C3", 8.0), ("C4", 8.0), ("C5", 10.0)] {
        assert_eq!(t.num(at), want, "{at}");
    }
    // Whole columns are still read up to the used range.
    t.set("D1", "=ROWS(FILTER(A:A,A:A<>\"\"))");
    assert_eq!(t.num("D1"), 2.0);
}

#[test]
fn spilled_blank_cells_show_zero() {
    let mut t = T::new();
    t.set("A1", "5");
    t.set("A3", "7");
    t.set("C1", "=A1:A4");
    assert_eq!(t.get("C2"), Value::Number(0.0));
    assert_eq!(t.get("C4"), Value::Number(0.0));
    t.set("D1", "=COUNT(C1:C4)");
    assert_eq!(t.num("D1"), 4.0);
    t.set("E1", "=A2:A3");
    assert_eq!(t.get("E1"), Value::Number(0.0));
    t.set("F1", "=SORT(A1:A3)");
    assert_eq!(t.get("F3"), Value::Number(0.0));
}

#[test]
fn let_lambda() {
    let mut t = T::new();
    t.set("A1", "=LET(x,2,y,3,x*y)");
    assert_eq!(t.num("A1"), 6.0);
    t.set("A2", "=LAMBDA(a,b,a+b)(2,3)");
    assert_eq!(t.num("A2"), 5.0);
    t.set("A3", "=REDUCE(0,{1,2,3},LAMBDA(acc,v,acc+v))");
    assert_eq!(t.num("A3"), 6.0);
    t.set("A4", "=SUM(MAP({1,2,3},LAMBDA(v,v*v)))");
    assert_eq!(t.num("A4"), 14.0);
}

#[test]
fn let_lambda_names_ignore_case_in_any_script() {
    let mut t = T::new();
    t.set("A1", "=LET(dług,100,DŁUG*2)");
    assert_eq!(t.num("A1"), 200.0);
    t.set("A2", "=LAMBDA(λ,ISOMITTED(Λ))()");
    assert_eq!(t.get("A2"), Value::Bool(true));
    t.set("A3", "=LAMBDA(ćma,ĆMA+1)(1)");
    assert_eq!(t.num("A3"), 2.0);
    t.set("A4", "=LET(ŻAR,LAMBDA(x,x*3),żar(2))");
    assert_eq!(t.num("A4"), 6.0);
    t.set("A5", "=LET(λ,LAMBDA(x,x+1),SUM(MAP({1,2},Λ)))");
    assert_eq!(t.num("A5"), 5.0);
    // `ß` upper-cases to `SS`, yet `ẞ` is its capital.
    t.set("A6", "=LET(ß,100,ẞ*2)");
    assert_eq!(t.num("A6"), 200.0);
    // Dotless ı is a different name from i.
    t.set("A7", "=LET(i,1,ı,2,i)");
    assert_eq!(t.num("A7"), 1.0);
}

#[test]
fn builtin_call_spelling_does_not_change_dispatch() {
    let mut t = T::new();
    t.wb.names.push(gridcraft_model::DefinedName {
        name: "IsRef".into(),
        scope: None,
        formula: "LAMBDA(x,FALSE)".into(),
        comment: String::new(),
        hidden: false,
        uid: Default::default(),
        legacy_grid: false,
    });
    t.set("A1", "1");
    // Bypass the parser's uppercasing: a stored AST can already have the old spelling.
    let formula = Formula::from_expr(gridcraft_formula::Expr::Call("IsRef".into(), vec![gridcraft_formula::parse("A1").unwrap()]));
    assert_eq!(formula.text(), "IsRef(A1)");
    t.wb.sheet_mut(0).unwrap().cells.set(c("B1"), Cell::formula(formula));
    t.calc.cells_changed(&mut t.wb, &[(0, c("B1"))]);
    assert_eq!(t.get("B1"), Value::Bool(true));
}

/// Batch 5 `x30-lambda-collisions`: `_xludf.` calls the workbook name, never the built-in, and
/// follows what the name reads; a LET variable holding a LAMBDA comes before a newer function
/// of its name. An unprefixed call in the model is the built-in, and so is a LET-bound call of
/// an older function (unmeasured).
#[test]
fn future_function_names_bind_xludf_calls_and_let_variables() {
    let mut t = T::new();
    t.wb.names.push(gridcraft_model::DefinedName {
        name: "VStack".into(),
        scope: None,
        formula: "LAMBDA(x,$D$1+x)".into(),
        comment: String::new(),
        hidden: false,
        uid: Default::default(),
        legacy_grid: false,
    });
    t.set("D1", "10");
    t.set("B1", "=_xludf.VStack(1)");
    assert_eq!(t.num("B1"), 11.0);
    t.set("D1", "20");
    assert_eq!(t.num("B1"), 21.0);
    t.set("B2", "=VSTACK(1)");
    assert_eq!(t.num("B2"), 1.0);
    t.set("B3", "=LET(vstack,LAMBDA(x,5),vstack(1))");
    assert_eq!(t.num("B3"), 5.0);
    t.set("B4", "=LET(sum,LAMBDA(x,5),sum(1))");
    assert_eq!(t.num("B4"), 1.0);
    t.set("B5", "=LAMBDA(_xludf.VStack(1))()");
    assert_eq!(t.num("B5"), 21.0);
}

/// An explicitly qualified call of a newer function binds the built-in even where a LET or
/// LAMBDA variable of its name is in scope: Excel gives 1 for
/// `LET(vstack,LAMBDA(x,5),_xlfn.VSTACK(1))`, while the unprefixed call in the same LET still
/// takes the variable (5) and, with a workbook LAMBDA `VStack`, `_xlfn.VSTACK(1)` outside any LET
/// is the built-in and `_xludf.VStack(1)` the name (Excel for Mac 16.115.2, object-model
/// measurement of a synthetic workbook). The model keeps the qualification only where a variable
/// would otherwise take the call.
#[test]
fn qualified_builtin_call_beats_a_let_variable_of_its_name() {
    let mut t = T::new();
    t.wb.names.push(gridcraft_model::DefinedName {
        name: "VStack".into(),
        scope: None,
        formula: "LAMBDA(x,\"lam\")".into(),
        comment: String::new(),
        hidden: false,
        uid: Default::default(),
        legacy_grid: false,
    });
    let text = |t: &T, at: &str| t.wb.sheet(0).unwrap().cell(c(at)).and_then(|cell| cell.formula.as_ref()).map(|f| f.text().into_owned());
    t.set("A1", "=LET(vstack,LAMBDA(x,5),_xlfn.VSTACK(1))");
    assert_eq!(t.num("A1"), 1.0);
    assert_eq!(text(&t, "A1").as_deref(), Some("LET(vstack,LAMBDA(x,5),_xlfn.VSTACK(1))"));
    t.set("A2", "=LET(vstack,LAMBDA(x,5),VSTACK(1))");
    assert_eq!(t.num("A2"), 5.0);
    t.set("A3", "=_xlfn.VSTACK(1)");
    assert_eq!(t.num("A3"), 1.0);
    assert_eq!(text(&t, "A3").as_deref(), Some("VSTACK(1)"));
    t.set("A4", "=_xludf.VStack(1)");
    assert_eq!(t.get("A4"), Value::text("lam"));
    // A LAMBDA parameter shadows like a LET name; `_xlws.` functions keep their full prefix.
    t.set("A5", "=LAMBDA(vstack,_xlfn.VSTACK(1))(LAMBDA(x,5))");
    assert_eq!(t.num("A5"), 1.0);
    t.set("A6", "=LET(filter,LAMBDA(x,5),_xlfn._xlws.FILTER(8,TRUE))");
    assert_eq!(t.num("A6"), 8.0);
    assert_eq!(text(&t, "A6").as_deref(), Some("LET(filter,LAMBDA(x,5),_xlfn._xlws.FILTER(8,TRUE))"));
    // Without a variable of its name in scope (a LET name is not in scope in its own value), the
    // prefix carries nothing and the model drops it as usual.
    t.set("A7", "=LET(vstack,_xlfn.VSTACK(2),a,1,_xlfn.VSTACK(vstack+a))");
    assert_eq!(text(&t, "A7").as_deref(), Some("LET(vstack,VSTACK(2),a,1,_xlfn.VSTACK(vstack+a))"));
    assert_eq!(t.num("A7"), 3.0);
    t.set("A8", "=LET(a,1,_xlfn.VSTACK(a))");
    assert_eq!(text(&t, "A8").as_deref(), Some("LET(a,1,VSTACK(a))"));
}

#[test]
fn qualified_builtin_preserves_nested_binders_and_lambda_tail_dispatch() {
    let mut t = T::new();
    let mut failures = Vec::new();
    for (at, formula, expected) in [
        ("A1", "=LET(let,LAMBDA(x,99),_xlfn.LET(vstack,LAMBDA(x,5),_xlfn.VSTACK(1)))", 1.0),
        ("A2", "=LET(lambda,LAMBDA(x,99),_xlfn.LAMBDA(vstack,_xlfn.VSTACK(2))(LAMBDA(x,5)))", 2.0),
        ("A3", "=LET(ifna,LAMBDA(x,5),LAMBDA(_xlfn.IFNA(NA(),8))())", 8.0),
        ("A4", "=LET(single,LAMBDA(x,5),_xlfn.SINGLE(3))", 3.0),
        ("A5", "=LET(vstack,LAMBDA(x,5),LAMBDA(LET(vstack,_xlfn.VSTACK(4),vstack))())", 4.0),
        ("A6", "=LET(vstack,LAMBDA(x,5),_xlws.VSTACK(1))", 5.0),
        ("A7", "=LET(filter,LAMBDA(x,5),LAMBDA(_xlfn._xlws.FILTER(8,TRUE))())", 8.0),
    ] {
        t.set(at, formula);
        let actual = t.get(at);
        if actual != Value::Number(expected) {
            failures.push((formula, actual, expected));
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}

#[test]
fn qualified_future_call_is_not_resolved_as_a_defined_name() {
    let mut t = T::new();
    t.wb.names.push(gridcraft_model::DefinedName {
        name: "_xlfn.TRANSLATE".into(),
        scope: None,
        formula: "LAMBDA(x,99)".into(),
        comment: String::new(),
        hidden: false,
        uid: Default::default(),
        legacy_grid: false,
    });
    t.set("A1", "=LET(translate,LAMBDA(x,5),LAMBDA(_xlfn.TRANSLATE(1))())");
    assert_eq!(t.get("A1"), Value::Error(CellError::Name));
}

/// Integration X51 (X41 × X42): an index computed by a `_xludf.` name call is an index
/// expression, like the unprefixed call of the same LAMBDA. Its error beats a missed key and
/// invalid mode text (X41), and a valid index is resolved only on a hit.
#[test]
fn name_bound_lookup_index_takes_the_x41_expression_order() {
    let mut t = T::new();
    for (name, formula) in [("Bad", "LAMBDA(1/0)"), ("Two", "LAMBDA(2)")] {
        t.wb.names.push(gridcraft_model::DefinedName {
            name: name.into(),
            scope: None,
            formula: formula.into(),
            comment: String::new(),
            hidden: false,
            uid: Default::default(),
            legacy_grid: false,
        });
    }
    for (at, input) in [("D1", "1"), ("D2", "2"), ("E1", "10"), ("E2", "20")] {
        t.set(at, input);
    }
    let cases = [
        ("9", "Bad", "FALSE", Value::Error(CellError::Div0)),
        ("2", "Bad", r#""x""#, Value::Error(CellError::Div0)),
        ("2", "Two", "FALSE", Value::Number(20.0)),
        ("9", "Two", "FALSE", Value::Error(CellError::NA)),
    ];
    for (row, (key, name, mode, expected)) in cases.into_iter().enumerate() {
        for (col, call) in [("A", format!("_xludf.{name}()")), ("B", format!("{name}()"))] {
            let at = format!("{col}{}", row + 1);
            let formula = format!("=VLOOKUP({key},D1:E2,{call},{mode})");
            t.set(&at, &formula);
            assert_eq!(t.get(&at), expected, "{at} {formula}");
        }
    }
}

/// `text` parsed, with its outer call spelled `name`, as a stored tree may still spell it.
fn respelled_call(text: &str, name: &str) -> Formula {
    let Ok(gridcraft_formula::Expr::Call(_, args)) = gridcraft_formula::parse(text) else { panic!("{text} is not a call") };
    Formula::from_expr(gridcraft_formula::Expr::Call(name.into(), args))
}

/// A mixed-case spelling of a built-in keeps the built-in's dependencies and result layout, not
/// only its value: INDIRECT recalculates when the cell it names changes, and PIVOTBY keeps its
/// empty combinations blank.
#[test]
fn builtin_call_spelling_keeps_dependencies_and_layout() {
    let mut t = T::new();
    t.set("A1", "1");
    t.wb.sheet_mut(0).unwrap().cells.set(c("B1"), Cell::formula(respelled_call("INDIRECT(\"A1\")", "Indirect")));
    t.calc.cells_changed(&mut t.wb, &[(0, c("B1"))]);
    assert_eq!(t.num("B1"), 1.0);
    t.set("A1", "5");
    assert_eq!(t.num("B1"), 5.0);
    for (i, (k, col, v)) in [("a", "x", 1), ("b", "x", 2), ("a", "y", 3)].iter().enumerate() {
        t.set(&format!("D{}", i + 1), k);
        t.set(&format!("E{}", i + 1), col);
        t.set(&format!("F{}", i + 1), &v.to_string());
    }
    t.wb.sheet_mut(0).unwrap().cells.set(c("H1"), Cell::formula(respelled_call("PIVOTBY(D1:D3,E1:E3,F1:F3,SUM)", "PivotBy")));
    t.calc.cells_changed(&mut t.wb, &[(0, c("H1"))]);
    assert_eq!((t.get("I1"), t.num("I3")), (Value::from("x"), 2.0));
    // b has no y value: the report leaves that cell blank.
    assert_eq!(t.get("J3"), Value::Empty);
}

#[test]
fn functions_given_by_name() {
    let mut t = T::new();
    for (i, (k, v)) in [("a", 1), ("b", -2), ("a", 3)].iter().enumerate() {
        t.set(&format!("A{}", i + 1), k);
        t.set(&format!("B{}", i + 1), &v.to_string());
    }
    t.set("D1", "=BYROW(B1:B3,SUM)");
    assert_eq!(t.num("D2"), -2.0);
    t.set("E1", "=MAP(B1:B3,ABS)");
    assert_eq!(t.num("E2"), 2.0);
    t.set("F1", "=REDUCE(0,B1:B3,SUM)");
    assert_eq!(t.num("F1"), 2.0);
    t.set("G1", "=GROUPBY(A1:A3,B1:B3,SUM,0,0)");
    assert_eq!(t.get("G1"), Value::from("a"));
    assert_eq!(t.num("H1"), 4.0);
    // A LET variable of that name is still the variable.
    t.set("J1", "=LET(ABS,LAMBDA(x,x*10),SUM(MAP(B1:B3,ABS)))");
    assert_eq!(t.num("J1"), 20.0);
}

#[test]
fn groupby_and_pivotby_take_a_lambda() {
    let mut t = T::new();
    for (i, (k, c, v)) in [("a", "x", 1), ("b", "x", 2), ("a", "y", 3)].iter().enumerate() {
        t.set(&format!("A{}", i + 1), k);
        t.set(&format!("B{}", i + 1), c);
        t.set(&format!("C{}", i + 1), &v.to_string());
    }
    t.set("E1", "=GROUPBY(A1:A3,C1:C3,LAMBDA(x,SUM(x)))");
    assert_eq!(t.get("E1"), Value::from("a"));
    assert_eq!(t.num("F1"), 4.0);
    assert_eq!(t.get("E2"), Value::from("b"));
    assert_eq!(t.num("F2"), 2.0);
    assert_eq!(t.get("E3"), Value::from("Total"));
    assert_eq!(t.num("F3"), 6.0);
    // A LET-bound lambda, called once per group with that group's values.
    t.set("H1", "=LET(f,LAMBDA(v,ROWS(v)*10),GROUPBY(A1:A3,C1:C3,f))");
    assert_eq!(t.num("I1"), 20.0);
    assert_eq!(t.num("I3"), 30.0);
    // PIVOTBY: rows a, b, Total; columns x, y, Total.
    t.set("K1", "=PIVOTBY(A1:A3,B1:B3,C1:C3,LAMBDA(x,SUM(x)))");
    assert_eq!(t.get("L1"), Value::from("x"));
    assert_eq!(t.num("L2"), 1.0);
    assert_eq!(t.num("M2"), 3.0);
    assert_eq!(t.num("N4"), 6.0);
    // Neither a function nor a lambda.
    t.set("P1", "=GROUPBY(A1:A3,C1:C3,TRUE)");
    assert_eq!(t.get("P1"), Value::Error(CellError::Value));
}

#[test]
fn lambda_argument_count() {
    let mut t = T::new();
    t.wb.names.push(gridcraft_model::DefinedName {
        name: "AddPair".into(),
        scope: None,
        formula: "LAMBDA(a,b,a+b)".into(),
        comment: String::new(),
        hidden: false,
        uid: Default::default(),
        legacy_grid: false,
    });
    t.calc.rebuild(&t.wb);
    let omit = "LAMBDA(x,y,IF(ISOMITTED(y),\"Missing\",x+y))";
    t.set("A1", "=LAMBDA(a,b,a+b)(2)");
    t.set("A2", "=LAMBDA(a,b,a+b)(2,3,4)");
    t.set("A3", &format!("={omit}(1,)"));
    t.set("A4", &format!("={omit}(1)"));
    t.set("A5", &format!("={omit}(1,2)"));
    t.set("A6", "=LAMBDA(7)()");
    t.set("A7", "=AddPair(2)");
    t.set("A8", "=AddPair(2,3)");
    assert_eq!(t.get("A1"), Value::Error(CellError::Value));
    assert_eq!(t.get("A2"), Value::Error(CellError::Value));
    assert_eq!(t.get("A3"), Value::Text("Missing".into()));
    assert_eq!(t.get("A4"), Value::Error(CellError::Value));
    assert_eq!(t.num("A5"), 3.0);
    assert_eq!(t.num("A6"), 7.0);
    assert_eq!(t.get("A7"), Value::Error(CellError::Value));
    assert_eq!(t.num("A8"), 5.0);
    t.set("A9", "=LAMBDA(x,ISOMITTED(x))()");
    assert_eq!(t.get("A9"), Value::Bool(true));
}

/// Optional parameters (`[b]`, `_xlop.b` in a file) may be left out at the end of a call, and are
/// then omitted. Excel's cached results in a public test workbook.
#[test]
fn lambda_optional_parameters() {
    let mut t = T::new();
    let f = "LAMBDA(a,_xlop.b,IF(ISOMITTED(b),a/2,a*b))";
    t.set("A1", &format!("={f}(12)"));
    t.set("A2", &format!("={f}(12,3)"));
    t.set("A3", &format!("={f}(12,3,4)"));
    t.set("A4", &format!("=LET(half,{f},half(12))"));
    t.set("A5", &format!("={f}(12,Z1)"));
    t.set("A6", "=LAMBDA(a,b,_xlop.d,a+b)(12)");
    t.wb.names.push(gridcraft_model::DefinedName {
        name: "Recur".into(),
        scope: None,
        formula: "LAMBDA(n,_xlop.total,IF(n=0,IF(ISOMITTED(total),0,total),Recur(n-1,n+IF(ISOMITTED(total),0,total))))".into(),
        comment: String::new(),
        hidden: false,
        uid: Default::default(),
        legacy_grid: false,
    });
    t.calc.rebuild(&t.wb);
    t.set("A7", "=Recur(3)");
    assert_eq!(t.num("A1"), 6.0);
    assert_eq!(t.num("A2"), 36.0);
    assert_eq!(t.get("A3"), Value::Error(CellError::Value));
    assert_eq!(t.num("A4"), 6.0);
    assert_eq!(t.num("A5"), 0.0);
    assert_eq!(t.get("A6"), Value::Error(CellError::Value));
    assert_eq!(t.num("A7"), 6.0);
}

#[test]
fn a_lambda_that_calls_itself_without_end_is_num_on_a_small_stack() {
    // 1 MiB is the main thread's stack on Windows, where commands, recalculation and file open run.
    let handle = std::thread::Builder::new()
        .stack_size(1 << 20)
        .spawn(|| {
            let mut t = T::new();
            t.wb.names.push(gridcraft_model::DefinedName {
                name: "LOOP".into(),
                scope: None,
                formula: "LAMBDA(n,LOOP(n))".into(),
                comment: String::new(),
                hidden: false,
                uid: Default::default(),
                legacy_grid: false,
            });
            t.calc.rebuild(&t.wb);
            let endless = "=LET(f,LAMBDA(g,x,g(g,x)),f(f,1))";
            t.set("A1", endless);
            t.set("A2", "=LOOP(1)");
            t.set("A3", "=LET(F,LAMBDA(me,n,IF(n<=0,0,1+SUM(MAP({1},LAMBDA(v,me(me,n-1)))))),F(F,100000))");
            t.set("A4", "=LET(F,LAMBDA(me,n,IF(n<=0,0,1+me(me,n-1))),F(F,131))");
            let evaluated = crate::evaluate(&t.wb, 0, c("B1"), endless);
            [t.get("A1"), t.get("A2"), t.get("A3"), evaluated, t.get("A4")]
        })
        .expect("spawn");
    let [endless, endless_name, through_map, evaluated, countdown] = handle.join().expect("recursion must not overflow the stack");
    assert_eq!(endless, Value::Error(CellError::Num));
    assert_eq!(endless_name, Value::Error(CellError::Num));
    assert_eq!(through_map, Value::Error(CellError::Num));
    assert_eq!(evaluated, Value::Error(CellError::Num));
    assert_eq!(countdown, Value::Number(131.0));
}

#[test]
fn a_recursive_lambda_stops_at_the_same_call_on_any_stack_size() {
    let run = |stack: usize| {
        std::thread::Builder::new()
            .stack_size(stack)
            .spawn(|| {
                let mut wb = Workbook::new();
                wb.names.push(gridcraft_model::DefinedName {
                    name: "CNT".into(),
                    scope: None,
                    formula: "LAMBDA(n,IF(n=0,0,1+CNT(n-1)))".into(),
                    comment: String::new(),
                    hidden: false,
                    uid: Default::default(),
                    legacy_grid: false,
                });
                // W's call to `f` is a tail call, so a wrapped call level costs one call in progress, not two. A tail call reuses its frame, so the tail chain is bounded by `MAX_TAIL_CALLS`, as in Excel
                // (5,459 ok, 5,460 #NUM!). F(F,n) otherwise has n + 1 calls in progress at its deepest; W adds
                // one more call per step.
                let tail = |n: u32| format!("=LET(F,LAMBDA(me,n,IF(n=0,0,me(me,n-1))),F(F,{n}))");
                let wrapped = |n: u32| format!("=LET(W,LAMBDA(f,k,f(f,k)),F,LAMBDA(me,n,IF(n<=0,0,1+W(me,n-1))),F(F,{n}))");
                [tail(5459), tail(5460), wrapped(69), wrapped(70), "=CNT(131)".to_string()].map(|f| crate::evaluate(&wb, 0, c("B1"), &f))
            })
            .expect("spawn")
            .join()
            .expect("recursion must not overflow the stack")
    };
    let small = run(1 << 20);
    assert_eq!(small, [Value::Number(0.0), Value::Error(CellError::Num), Value::Number(69.0), Value::Number(70.0), Value::Number(131.0)]);
    assert_eq!(run(64 << 20), small);
}

#[test]
fn tail_call_uses_defined_name_shift_and_restores_the_shared_formula_shift() {
    let mut t = T::new();
    for (at, value) in [("A1", "100"), ("A2", "200"), ("B1", "3"), ("B2", "9")] {
        t.set(at, value);
    }
    t.wb.names.push(gridcraft_model::DefinedName {
        name: "ADD_STORED".into(),
        scope: None,
        formula: "LAMBDA(n,n+$B1)".into(),
        comment: String::new(),
        hidden: false,
        uid: Default::default(),
        legacy_grid: false,
    });
    let sh = t.wb.sheet_mut(0).unwrap();
    for (at, text) in [("C1", "LAMBDA(x,ADD_STORED(x))(A1)+A1"), ("D1", "LAMBDA(x,0+ADD_STORED(x))(A1)+A1")] {
        let base = std::sync::Arc::new(gridcraft_formula::parse(text).unwrap());
        sh.cells.set(c(at), Cell::formula(Formula::from_shared(base, 1, 0)));
    }
    t.calc.recalc_all(&mut t.wb);
    // Both arguments and the caller's final A1 use A2. The defined name's body uses B1.
    assert_eq!((t.num("C1"), t.num("D1")), (403.0, 403.0));
}

#[test]
fn a_tail_recursive_lambda_reaches_excels_depth_on_a_small_stack() {
    // Excel (measured): a tail countdown is 0 at 5,000 and 5,459 and #NUM! at 5,460 and 10,000.
    let run = |stack: usize| {
        std::thread::Builder::new()
            .stack_size(stack)
            .spawn(|| {
                let mut wb = Workbook::new();
                wb.names.push(gridcraft_model::DefinedName {
                    name: "TAILN".into(),
                    scope: None,
                    formula: "LAMBDA(n,IF(n=0,0,TAILN(n-1)))".into(),
                    comment: String::new(),
                    hidden: false,
                    uid: Default::default(),
                    legacy_grid: false,
                });
                let tail = |n: u32| format!("=LET(F,LAMBDA(me,n,IF(n=0,0,me(me,n-1))),F(F,{n}))");
                // The same chain through parentheses and an applied lambda, and one that returns the base case's value.
                let paren = "=LET(F,LAMBDA(me,n,IF(n=0,7,(me(me,n-1)))),F(F,5000))".to_string();
                let invoke = "=LET(F,LAMBDA(me,n,IF(n=0,7,LAMBDA(a,b,me(me,a))(n-1,0))),F(F,2000))".to_string();
                let endless = "=LET(f,LAMBDA(g,x,g(g,x)),f(f,1))".to_string();
                // Each call passes a closure that captures the last, 5,000 deep: releasing them must not recurse.
                let closures = "=LET(F,LAMBDA(me,n,acc,IF(n=0,0,me(me,n-1,LAMBDA(x,acc)))),F(F,5000,0))".to_string();
                [tail(5000), tail(5459), tail(5460), tail(10000), paren, invoke, endless, "=TAILN(5000)".to_string(), closures]
                    .map(|f| crate::evaluate(&wb, 0, c("B1"), &f))
            })
            .expect("spawn")
            .join()
            .expect("tail recursion must not overflow the stack")
    };
    let num = Value::Error(CellError::Num);
    let small = run(1 << 20);
    assert_eq!(
        small,
        [
            Value::Number(0.0),
            Value::Number(0.0),
            num.clone(),
            num.clone(),
            Value::Number(7.0),
            Value::Number(7.0),
            num,
            Value::Number(0.0),
            Value::Number(0.0)
        ]
    );
    assert_eq!(run(64 << 20), small);
}

#[test]
fn a_recursive_lambda_that_reads_another_cells_recursive_lambda_shares_the_stack() {
    let run = |stack: usize| {
        std::thread::Builder::new()
            .stack_size(stack)
            .spawn(|| {
                // Row-major order calculates A1 first, so each cell below is calculated on demand
                // at the deepest call of the one above it.
                let countdown = |then: &str| format!("=LET(F,LAMBDA(me,n,IF(n<=0,{then},1+me(me,n-1))),F(F,131))");
                let mut wb = Workbook::new();
                let sheet = wb.sheet_mut(0).expect("sheet");
                for (at, f) in [
                    ("A1", countdown("A2")),
                    ("A2", countdown("A3")),
                    ("A3", countdown("0")),
                    ("B1", countdown("B2")),
                    ("B2", "=LET(f,LAMBDA(g,x,g(g,x)),f(f,1))".to_string()),
                ] {
                    sheet.cells.set(c(at), Cell::formula(Formula::new(&f)));
                }
                let mut calc = Calc::new();
                calc.recalc_all(&mut wb);
                ["A1", "A2", "A3", "B1", "B2"].map(|at| wb.sheet(0).map(|s| s.value(c(at))).unwrap_or_default())
            })
            .expect("spawn")
            .join()
            .expect("recursion must not overflow the stack")
    };
    let small = run(1 << 20);
    let num = Value::Error(CellError::Num);
    assert_eq!(small, [Value::Number(393.0), Value::Number(262.0), Value::Number(131.0), num.clone(), num]);
    assert_eq!(run(64 << 20), small);
}

#[test]
fn names_and_sheets() {
    let mut t = T::new();
    t.wb.names.push(gridcraft_model::DefinedName {
        name: "Rate".into(),
        scope: None,
        formula: "0.5".into(),
        comment: String::new(),
        hidden: false,
        uid: Default::default(),
        legacy_grid: false,
    });
    t.wb.sheets.push(std::sync::Arc::new(gridcraft_model::Sheet::new("Data")));
    t.wb.sheet_mut(1).unwrap().set_value(c("A1"), Value::Number(8.0));
    t.calc.rebuild(&t.wb);
    t.set("A1", "=Rate*Data!A1");
    assert_eq!(t.num("A1"), 4.0);
    t.wb.sheet_mut(1).unwrap().set_value(c("A1"), Value::Number(10.0));
    t.calc.cells_changed(&mut t.wb, &[(1, c("A1"))]);
    assert_eq!(t.num("A1"), 5.0);
}

#[test]
fn name_referring_to_several_ranges() {
    let mut t = T::new();
    // As Excel writes it in `<definedName>`: a union with no parentheses around it.
    let union = "Sheet1!$A$1:$A$2,Sheet1!$C$1:$C$2";
    t.wb.names.push(gridcraft_model::DefinedName {
        name: "u".into(),
        scope: None,
        formula: union.into(),
        comment: String::new(),
        hidden: false,
        uid: Default::default(),
        legacy_grid: false,
    });
    for (at, v) in [("A1", "1"), ("A2", "2"), ("C1", "5"), ("C2", "7")] {
        t.set(at, v);
    }
    t.set("E1", "=SUM(u)");
    t.set("E2", "=AREAS(u)");
    t.set("E3", "=MIN(u)");
    t.set("E4", "=INDEX(u,2,1,2)");
    assert_eq!((t.num("E1"), t.num("E2"), t.num("E3"), t.num("E4")), (15.0, 2.0, 1.0, 7.0));
    t.set("C2", "70");
    assert_eq!(t.num("E1"), 78.0);
}

#[test]
fn linked_saved_value_recalculates_through_union_name() {
    use gridcraft_model::DefinedName;
    let mut t = T::new();
    t.wb.names.push(DefinedName {
        name: "u".into(),
        scope: None,
        formula: "Sheet1!$A$1:$A$2,Sheet1!$C$1:$C$2".into(),
        comment: String::new(),
        hidden: false,
        uid: Default::default(),
        legacy_grid: false,
    });
    for (at, value) in [("A1", "1"), ("A2", "2"), ("C1", "5"), ("C2", "7")] {
        t.set(at, value);
    }
    let mut cell = Cell::formula(Formula::new("=[1]!Broken+SUM(u)"));
    cell.value = Value::Number(99.0);
    t.wb.external_books = vec![gridcraft_model::ExternalBook { opaque: true, ..Default::default() }].into();
    t.wb.sheet_mut(0).unwrap().cells.set(c("E1"), cell);
    t.calc.cells_changed(&mut t.wb, &[(0, c("E1"))]);
    assert_eq!(t.get("E1"), Value::Number(99.0));
    t.set("A1", "3");
    assert_eq!(t.get("E1"), Value::Error(CellError::Ref));
}
#[test]
fn legacy_array_formulas_fill_their_range() {
    let mut t = T::new();
    t.set("A1", "1");
    t.set("A2", "2");
    let cse = |t: &mut T, at: &str, formula: &str, range: &str| {
        let mut f = Formula::new(formula);
        f.array = gridcraft_core::RangeRef::parse(range);
        t.wb.sheet_mut(0).unwrap().cells.set(c(at), Cell::formula(f));
        t.calc.cells_changed(&mut t.wb, &[(0, c(at))]);
    };
    // Past the result: #N/A. A single column repeats across the range.
    cse(&mut t, "C1", "=A1:A2*2", "C1:D3");
    cse(&mut t, "F1", "=A1:A2*2", "F1");
    cse(&mut t, "G1", "=5", "G1:G2");
    assert_eq!(t.num("C2"), 4.0);
    assert_eq!(t.num("D2"), 4.0);
    assert_eq!(t.get("C3"), Value::Error(CellError::NA));
    // A smaller range shows only part of the result and never spills.
    assert_eq!(t.num("F1"), 2.0);
    assert_eq!(t.get("F2"), Value::Empty);
    assert_eq!(t.num("G2"), 5.0);
    // A range too large to fill is an error, not an allocation of every cell.
    cse(&mut t, "H1", "=1", "H1:XFD1048576");
    assert_eq!(t.get("H1"), Value::Error(CellError::Num));
}

#[test]
fn array_broadcast_result_is_capped() {
    // A full column against a full row broadcasts to 1048576 x 16384 (17 billion cells, about
    // 400 GB): each operand is within its own cap, so only the product check stops the abort.
    let mut t = T::new();
    let col = "SEQUENCE(1048576)";
    let row = "SEQUENCE(1,16384)";
    for (at, formula) in [
        ("A1", format!("=ROWS({col}*{row})")),
        ("A2", format!("=ROWS({col}&{row})")),
        ("A3", format!("=ROWS({col}>{row})")),
        ("A4", format!("=ROWS(IF({col},{row}))")),
        ("A5", format!("=ROWS(IF({col}>0,1,{row}))")),
        ("A6", format!("=ROWS(TEXT({col},{row}))")),
        ("A7", format!("=ROWS(MAP({col},{row},LAMBDA(a,b,a)))")),
    ] {
        t.set(at, &formula);
        assert_eq!(t.get(at), Value::Error(CellError::Num), "{formula}");
    }
    // Broadcasts within the cap are unchanged.
    t.set("C1", "=SUM(SEQUENCE(3)*SEQUENCE(1,4))");
    assert_eq!(t.num("C1"), 60.0);
    t.set("C2", "=SUM(IF(SEQUENCE(2)>1,SEQUENCE(1,3),0))");
    assert_eq!(t.num("C2"), 6.0);
    t.set("C3", "=COLUMNS(TEXT(SEQUENCE(2),SEQUENCE(1,5)))");
    assert_eq!(t.num("C3"), 5.0);
}

/// MAP refuses a result past `MAX_CELLS` by its checked product, before allocating it (the
/// 2^32-cell wrap that a 32-bit `usize` product would turn into 0 is pinned in
/// `broadcast_len_rejects_a_product_that_wraps_to_zero_on_32_bits`; `SEQUENCE` tops out at
/// 16384 columns, so the widest product it can build is 16384 squared).
#[test]
fn map_caps_its_result_size() {
    let mut t = T::new();
    for (at, formula) in
        [("A1", "=MAP(SEQUENCE(4001),SEQUENCE(1,4000),LAMBDA(a,b,a))"), ("A2", "=MAP(SEQUENCE(16384),SEQUENCE(1,16384),LAMBDA(a,b,a))")]
    {
        t.set(at, formula);
        assert_eq!(t.get(at), Value::Error(CellError::Num), "{formula}");
    }
    // Within the cap the broadcast shape is unchanged.
    t.set("A3", "=ROWS(MAP(SEQUENCE(3),SEQUENCE(1,2),LAMBDA(a,b,a+b)))");
    t.set("A4", "=COLUMNS(MAP(SEQUENCE(3),SEQUENCE(1,2),LAMBDA(a,b,a+b)))");
    assert_eq!((t.num("A3"), t.num("A4")), (3.0, 2.0));
}

#[test]
fn text_function() {
    let mut t = T::new();
    t.set("A1", "=TEXT(1234.5,\"#,##0.00\")");
    assert_eq!(t.get("A1"), Value::from("1,234.50"));
}

#[test]
fn long_operator_chains() {
    let mut t = T::new();
    t.set("A1", "1");
    // 1,000 additions: a formula of 3,000 characters, well within Excel's 8,192.
    t.set("B1", &format!("={}", vec!["A1"; 1000].join("+")));
    assert_eq!(t.num("B1"), 1000.0);
    t.set("B2", &format!("=5{}", "+1-1".repeat(600)));
    assert_eq!(t.num("B2"), 5.0);
}

#[test]
fn flat_chains_as_long_as_excel_allows() {
    // Values observed in Excel (#916): a flat chain has no operand limit below the 8,192-character
    // formula limit, which `=1+1+…` with 4,096 operands meets exactly. On a 1 MiB stack, as on
    // the Windows main thread.
    std::thread::Builder::new()
        .stack_size(1 << 20)
        .spawn(|| {
            let chain = |op: &str, item: &str, n: usize| format!("={}", vec![item; n].join(op));
            let mut t = T::new();
            for r in 1..=1500 {
                t.set(&format!("A{r}"), "1");
            }
            t.set("B1", &chain("+", "1", 401));
            t.set("B2", &chain("+", "1", 4096));
            t.set("B3", &chain("-", "1", 2000));
            t.set("B4", &chain("*", "1", 4096));
            t.set("B5", &chain("/", "2", 4096));
            t.set("B6", &chain("^", "1", 4096));
            t.set("B7", &chain("+", "1%", 2000));
            t.set("B8", "=1=1=1");
            t.set("B9", &format!("={}", (1..=1500).map(|r| format!("A{r}")).collect::<Vec<_>>().join("+")));
            t.set("B10", &chain("&", "1", 2000));
            for (at, want) in [("B1", 401.0), ("B2", 4096.0), ("B3", -1998.0), ("B4", 1.0), ("B5", 0.0), ("B6", 1.0), ("B9", 1500.0)] {
                assert_eq!(t.num(at), want, "{at}");
            }
            assert!((t.num("B7") - 20.0).abs() < 1e-9);
            assert_eq!(t.get("B8"), Value::Bool(false));
            assert_eq!(t.get("B10"), Value::text("1".repeat(2000)));
        })
        .expect("spawn")
        .join()
        .expect("long chains must not overflow the stack");
}

#[test]
fn subtotal_sum_accumulates_like_sum() {
    let mut t = T::new();
    // Excel's cached `SUBTOTAL(9,…)` over 1824.48, 6081.59 and 1520.4 in a public workbook is
    // 9426.47, the left-to-right binary64 sum; a compensated sum gives 9426.470000000001.
    t.set("A1", "1824.48");
    t.set("A2", "6081.59");
    t.set("A3", "1520.4");
    t.set("B1", "=SUBTOTAL(9,A1:A3)");
    t.set("B2", "=SUBTOTAL(109,A1:A3)");
    t.set("B3", "=SUM(A1:A3)");
    assert_eq!(t.num("B1"), 9426.47);
    assert_eq!(t.num("B2"), 9426.47);
    assert_eq!(t.num("B3"), 9426.47);
}

#[test]
fn subtotal_skips_hidden() {
    let mut t = T::new();
    t.set("A1", "1");
    t.set("A2", "2");
    t.set("A3", "3");
    t.wb.sheet_mut(0).unwrap().rows.insert(1, gridcraft_model::LineInfo { hidden: true, ..Default::default() });
    t.set("B1", "=SUBTOTAL(109,A1:A3)");
    t.set("B2", "=SUBTOTAL(9,A1:A3)");
    assert_eq!(t.num("B1"), 4.0);
    assert_eq!(t.num("B2"), 6.0);
}

#[test]
fn subtotal_109_skips_nested_subtotal() {
    let mut t = T::new();
    t.set("A1", "2");
    t.set("A2", "=SUBTOTAL(9,A1)");
    t.set("C1", "=SUBTOTAL(109,A1:A2)");
    t.set("C2", "=SUBTOTAL(9,A1:A2)");
    t.set("C3", "=SUBTOTAL(109,A1)");
    assert_eq!(t.num("C1"), 2.0);
    assert_eq!(t.num("C2"), 2.0);
    assert_eq!(t.num("C3"), 2.0);
    // Manually hidden rows are still left out by 109 only.
    let mut t = T::new();
    t.set("A1", "1");
    t.set("A2", "2");
    t.set("A3", "=SUBTOTAL(9,A1:A2)");
    t.wb.sheet_mut(0).unwrap().rows.insert(1, gridcraft_model::LineInfo { hidden: true, ..Default::default() });
    t.set("B1", "=SUBTOTAL(109,A1:A3)");
    t.set("B2", "=SUBTOTAL(9,A1:A3)");
    assert_eq!(t.num("B1"), 1.0);
    assert_eq!(t.num("B2"), 3.0);
}

/// One value stored in the sheet's last cell makes `A:XFD` trim to ~17 billion cells. SUBTOTAL
/// and AGGREGATE used to read every one of them into a vector (an abort on open, #2175); now
/// every argument is charged against `MAX_CELLS` before any cell is read, and `#NUM!` comes back.
#[test]
fn subtotal_and_aggregate_cap_cells_visited() {
    let mut t = T::new();
    t.set("XFD1048576", "1");
    let formulas = [
        "=SUBTOTAL(9,A:XFD)",
        "=SUBTOTAL(109,1:1048576)",
        "=AGGREGATE(9,6,A:XFD)",
        "=AGGREGATE(14,7,A:XFD,1)",
        // A:J and K:T are about 10.5 million cells each: under the limit alone, over it together,
        // so the second area is refused before the first is read.
        "=SUBTOTAL(9,A:J,K:T)",
        "=AGGREGATE(9,4,(A:J,K:T))",
    ];
    for (i, f) in formulas.iter().enumerate() {
        let at = format!("B{}", i + 1);
        t.set(&at, f);
        assert_eq!(t.get(&at), Value::Error(CellError::Num), "{f}");
    }

    // Whole columns and rows still clip to the used range when it is small.
    let mut t = T::new();
    t.set("A1", "1");
    t.set("B2", "2");
    t.set("C2", "#N/A");
    t.set("E5", "=SUBTOTAL(9,A:B)");
    t.set("E6", "=AGGREGATE(9,6,1:2)");
    t.set("E7", "=AGGREGATE(14,6,A:C,1)");
    assert_eq!((t.num("E5"), t.num("E6"), t.num("E7")), (3.0, 3.0, 2.0));
}

/// SUBTOTAL leaves out rows a filter hides for every function number, while 1-11 keep rows
/// hidden by hand (as in ConditionalFormattingSamples.xlsx, where `SUBTOTAL(9,Table69[Sales])`
/// under a filtered table adds only the visible rows).
#[test]
fn subtotal_skips_filtered_rows() {
    use gridcraft_model::{AutoFilter, FilterCriterion, LineInfo};
    let mut t = T::new();
    for (i, v) in [1, 2, 4, 8, 16, 32].iter().enumerate() {
        t.set(&format!("A{}", i + 2), &v.to_string());
        t.set(&format!("C{}", i + 2), &v.to_string());
    }
    let crit = || vec![(0, FilterCriterion::Custom { a: (">".into(), "1".into()), b: None, and: false })];
    let sh = t.wb.sheet_mut(0).unwrap();
    sh.tables.push(gridcraft_model::Table {
        id: 1,
        name: "Sales".into(),
        xlsx_name: None,
        range: gridcraft_core::RangeRef::parse("A1:A7").unwrap(),
        header_row: true,
        totals_row: false,
        columns: vec![gridcraft_model::TableColumn {
            name: "Amount".into(),
            totals: Default::default(),
            totals_label: None,
            formula: None,
            unique_name: None,
            query_field_id: None,
            xml: None,
        }],
        style: String::new(),
        banded_rows: false,
        banded_cols: false,
        first_col: false,
        last_col: false,
        filter_button: true,
        filter: crit(),
        table_type: None,
        connection_id: None,
        uid: Default::default(),
        query_table: None,
    });
    sh.autofilter = Some(AutoFilter { range: gridcraft_core::RangeRef::parse("C1:C7").unwrap(), criteria: crit() });
    // Rows 3 and 5 are filtered out; row 9 (outside both filters) is hidden by hand.
    for row in [2, 4, 8] {
        sh.rows.insert(row, LineInfo { hidden: true, ..Default::default() });
    }
    t.set("A9", "64");
    t.set("E1", "=SUBTOTAL(9,Sales[Amount])");
    t.set("E2", "=SUBTOTAL(109,Sales[Amount])");
    t.set("E3", "=SUBTOTAL(9,C2:C7)");
    t.set("E4", "=SUBTOTAL(9,A2:A9)");
    t.set("E5", "=SUBTOTAL(109,A2:A9)");
    t.set("E6", "=SUBTOTAL(2,A2:A7)");
    t.set("E7", "=AGGREGATE(9,4,A2:A7)");
    for (at, want) in [("E1", 53.0), ("E2", 53.0), ("E3", 53.0), ("E4", 117.0), ("E5", 53.0), ("E6", 4.0), ("E7", 63.0)] {
        assert_eq!(t.num(at), want, "{at}");
    }
}

#[test]
fn aggregate_without_data_argument_is_an_error() {
    let mut t = T::new();
    t.set("A1", "1");
    t.set("A2", "2");
    t.set("D1", "=AGGREGATE(9,0)");
    t.set("D2", "=AGGREGATE(4,0)");
    t.set("D3", "=AGGREGATE(9,0,A1:A2)");
    t.set("D4", "=AGGREGATE(9,0,A3:A4)");
    t.set("D5", "=AGGREGATE(9,0,A1:A2,A1:A2)");
    assert_eq!(t.get("D1"), Value::Error(CellError::Value));
    assert_eq!(t.get("D2"), Value::Error(CellError::Value));
    assert_eq!(t.num("D3"), 3.0);
    assert_eq!(t.num("D4"), 0.0);
    assert_eq!(t.num("D5"), 6.0);
}

#[test]
fn recalc_all_after_load() {
    let mut t = T::new();
    let s = t.wb.sheet_mut(0).unwrap();
    s.cells.set(c("A1"), Cell::value(Value::Number(4.0)));
    s.cells.set(c("A2"), Cell::formula(Formula::new("=A1*2")));
    s.cells.set(c("A3"), Cell::formula(Formula::new("=A2+A1")));
    t.calc.recalc_all(&mut t.wb);
    assert_eq!(t.num("A3"), 12.0);
}

#[test]
fn sumif_sum_range_takes_the_criteria_size() {
    // Excel adds up the range that starts at sum_range's top-left cell with the criteria range's
    // height and width, whatever size sum_range has.
    let mut t = T::new();
    for (r, (k, v)) in [("a", 1), ("b", 2), ("a", 3)].iter().enumerate() {
        t.set(&format!("A{}", r + 1), k);
        t.set(&format!("B{}", r + 1), &v.to_string());
    }
    t.set("D1", "=SUMIF(A1:A3,\"a\",B1)");
    assert_eq!(t.num("D1"), 4.0);
    t.set("D2", "=AVERAGEIF(A1:A3,\"a\",B1)");
    assert_eq!(t.num("D2"), 2.0);
    t.set("D3", "=SUMIF(A1:A3,\"a\",B1:B2)");
    assert_eq!(t.num("D3"), 4.0);
    t.set("D4", "=SUMIF(A1:A3,\"a\",B1:F1)");
    assert_eq!(t.num("D4"), 4.0);
    t.set("D5", "=SUMIF(A1:A3,\"a\",B1:B99)");
    assert_eq!(t.num("D5"), 4.0);
    t.set("D6", "=SUMIF(A:A,\"a\",B1)");
    assert_eq!(t.num("D6"), 4.0);
    t.set("D7", "=SUMIF(A1:A3,\"a\",$B$2)");
    assert_eq!(t.num("D7"), 2.0); // B2:B4: rows 1 and 3 match → B2 + B4 (empty)
    t.set("D8", "=SUMIF(A1:A3,\"a\")");
    assert_eq!(t.num("D8"), 0.0);
    // A horizontal criteria range resizes across.
    t.set("H1", "1");
    t.set("I1", "0");
    t.set("J1", "1");
    t.set("H2", "10");
    t.set("I2", "20");
    t.set("J2", "30");
    t.set("D9", "=SUMIF(H1:J1,1,H2)");
    assert_eq!(t.num("D9"), 40.0);
    // The resized cells are precedents: editing one recalculates.
    t.set("B3", "5");
    assert_eq!(t.num("D1"), 6.0);
    assert_eq!(t.num("D2"), 3.0);
    assert_eq!(t.num("D3"), 6.0);
    assert_eq!(t.num("D4"), 6.0);
    assert_eq!(t.num("D6"), 6.0);
    // SUMIFS and AVERAGEIFS don't resize: different sizes are #VALUE!.
    t.set("D11", "=SUMIFS(B1,A1:A3,\"a\")");
    assert_eq!(t.get("D11"), Value::Error(CellError::Value));
    t.set("D12", "=AVERAGEIFS(B1:B2,A1:A3,\"a\")");
    assert_eq!(t.get("D12"), Value::Error(CellError::Value));
    t.set("D13", "=SUMIFS(B1:B3,A1:A3,\"a\")");
    assert_eq!(t.num("D13"), 6.0);
}

#[test]
fn sumif_resized_sum_range_stops_at_the_sheet_edge() {
    let mut t = T::new();
    t.set("A1", "a");
    t.set("A2", "a");
    t.set("B1048575", "5");
    t.set("B1048576", "7");
    t.set("C1", "=SUMIF(A1:A2,\"a\",B1048576)");
    assert_eq!(t.num("C1"), 7.0);
    t.set("C2", "=SUMIF(A1:A2,\"a\",B1048575)");
    assert_eq!(t.num("C2"), 12.0);
    t.set("C3", "=SUMIF(A1:B1,\"a\",XFD1)");
    assert_eq!(t.num("C3"), 0.0);
}

#[test]
fn sumif_resized_sum_range_on_another_sheet_and_through_a_name() {
    let mut t = T::new();
    t.wb.sheets.push(std::sync::Arc::new(gridcraft_model::Sheet::new("Data")));
    t.wb.names.push(gridcraft_model::DefinedName {
        name: "Amounts".into(),
        scope: None,
        formula: "Data!$B$1".into(),
        comment: String::new(),
        hidden: false,
        uid: Default::default(),
        legacy_grid: false,
    });
    for (r, k) in ["a", "b", "a"].iter().enumerate() {
        t.set(&format!("A{}", r + 1), k);
        t.wb.sheet_mut(1).unwrap().set_value(CellRef::new(r as u32, 1), Value::Number((r + 1) as f64));
    }
    t.calc.rebuild(&t.wb);
    t.set("C1", "=SUMIF(A1:A3,\"a\",Data!B1)");
    assert_eq!(t.num("C1"), 4.0);
    t.set("C2", "=AVERAGEIF(A1:A3,\"a\",Amounts)");
    assert_eq!(t.num("C2"), 2.0);
    t.wb.sheet_mut(1).unwrap().set_value(c("B3"), Value::Number(9.0));
    t.calc.cells_changed(&mut t.wb, &[(1, c("B3"))]);
    assert_eq!(t.num("C1"), 10.0);
    assert_eq!(t.num("C2"), 5.0);
}

// ---- Excel's snap to zero (observed on Windows Excel 16.0.20430; suite rows cancel-ulps, cancel-band, decimal-sum, excel-probe) ----

impl T {
    /// Stores an exact double, bypassing input parsing.
    fn put(&mut self, at: &str, x: f64) {
        self.wb.sheet_mut(0).unwrap().cells.set(c(at), Cell::value(Value::Number(x)));
        self.calc.cells_changed(&mut self.wb, &[(0, c(at))]);
    }
}

const ULP1: f64 = f64::EPSILON; // the spacing of doubles just above 1.0

#[test]
fn a_bare_root_add_or_sub_snaps_a_near_cancellation_to_zero() {
    let mut t = T::new();
    t.put("A1", 1.0);
    t.put("B1", 1.0 + ULP1); // one ulp apart: Excel shows 0, not -2.22e-16
    t.set("C1", "=A1-B1");
    t.set("C2", "=B1-A1");
    t.set("C3", "=A1+-B1");
    t.set("C4", "=0+A1-B1"); // the end of =0+A-B snaps too
    t.set("C5", "=SUM(A1,-B1)*1"); // the last addition of a SUM snaps even when SUM isn't the root
    t.put("D1", -(1.0 + ULP1));
    t.set("C6", "=SUM(A1,D1)");
    t.set("C7", "=A1+D1");
    for at in ["C1", "C2", "C3", "C4", "C5", "C6", "C7"] {
        assert_eq!(t.get(at), Value::Number(0.0), "{at}");
    }
    // The classic: 0.1+0.2-0.3 is 0 in Excel (5.55e-17 in IEEE).
    t.put("E1", 0.1);
    t.put("E2", 0.2);
    t.put("E3", 0.3);
    t.set("E4", "=E1+E2-E3");
    assert_eq!(t.get("E4"), Value::Number(0.0));
}

#[test]
fn sum_snaps_its_last_addition_when_it_folds_a_range_in_place() {
    // SUM, COUNT and AVERAGE fold ranges over the stored cells instead of calling SUM; the fold must
    // keep SUM's rule: only the last number added snaps, and a blank cell adds no number.
    let mut t = T::new();
    t.put("A1", 1.0);
    t.put("A2", -(1.0 + ULP1));
    t.set("C1", "=SUM(A1:A2)");
    t.set("C2", "=SUM(A1:A2,Z9)");
    t.set("C3", "=SUM(A1:A2,0)"); // the last addition is residue + 0: no snap
    t.set("C4", "=AVERAGE(A1:A2)"); // AVERAGE does not snap
    assert_eq!(t.get("C1"), Value::Number(0.0));
    assert_eq!(t.get("C2"), Value::Number(0.0));
    assert_eq!(t.get("C3"), Value::Number(-ULP1));
    assert_eq!(t.get("C4"), Value::Number(-ULP1 / 2.0));
}

#[test]
fn the_snap_threshold_is_two_to_the_e_minus_49_of_the_left_operand() {
    let mut t = T::new();
    t.put("A1", 1.0);
    // 7 ulps below the threshold of 8 ulps (2^-49): snaps. Exactly 8: does not.
    t.put("B1", 1.0 + 7.0 * ULP1);
    t.put("B2", 1.0 + 8.0 * ULP1);
    t.set("C1", "=A1-B1");
    t.set("C2", "=A1-B2");
    assert_eq!(t.get("C1"), Value::Number(0.0));
    assert_eq!(t.get("C2"), Value::Number(-8.0 * ULP1));
    // The binade is the LEFT operand's (observed on Windows Excel 16.0.20430, excel-probe-4.00044 to 00046).
    t.put("A3", 0.4999999999999998);
    t.put("B3", 0.5000000000000002);
    t.set("C3", "=A3-B3");
    t.set("C4", "=B3-A3");
    assert_eq!(t.get("C3"), Value::Number(-4.440892098500626e-16));
    assert_eq!(t.get("C4"), Value::Number(0.0));
}

#[test]
fn the_snap_does_not_apply_inside_parentheses_unary_if_or_inner_steps() {
    let mut t = T::new();
    t.put("A1", 1.0);
    t.put("B1", 1.0 + ULP1);
    let residue = 1.0 - (1.0 + ULP1);
    for (at, f) in [
        ("C1", "=(A1-B1)"),
        ("C2", "=+(A1-B1)"),
        ("C3", "=-(B1-A1)"),
        ("C4", "=IF(TRUE,A1-B1)"),
        ("C5", "=A1-B1+0"),       // the root is the +0; the inner subtraction is not a root
        ("C6", "=SUM(A1,-B1,0)"), // the last addition is residue+0
    ] {
        t.set(at, f);
        assert_eq!(t.get(at), Value::Number(residue), "{f}");
    }
    // Observed on Windows Excel 16.0.20430: =SUM(A-B) does not snap (the subtraction is an inner step, the SUM's
    // last addition is residue + 0), and neither does a root that adds a zero.
    t.set("C7", "=SUM(A1-B1)");
    t.set("C8", "=A1-B1-0");
    assert_eq!(t.get("C7"), Value::Number(residue));
    assert_eq!(t.get("C8"), Value::Number(residue));
    // Only the LAST addition of a SUM snaps: 3+1e16-1e16 is 4, not 0.
    t.put("D1", 3.0);
    t.put("D2", 1e16);
    t.put("D3", -1e16);
    t.put("D4", 0.0);
    t.set("E1", "=SUM(D1:D4)");
    assert_eq!(t.get("E1"), Value::Number(4.0));
}

#[test]
fn same_sign_and_exact_arithmetic_never_snap() {
    let mut t = T::new();
    t.put("A1", 1e-20);
    t.put("B1", 2e-20);
    t.set("C1", "=A1+B1"); // a tiny sum of small numbers is not a cancellation
    t.set("C2", "=A1-B1");
    t.put("A2", 3.0);
    t.put("B2", 2.0);
    t.set("C3", "=A2-B2");
    assert_eq!(t.num("C1"), 1e-20 + 2e-20);
    assert_eq!(t.num("C2"), 1e-20 - 2e-20);
    assert_eq!(t.num("C3"), 1.0);
}

#[test]
fn the_snap_threshold_follows_the_left_operand_across_a_binade_boundary() {
    // Observed on Windows Excel 16.0.20430, snap probe rows 226, 231 and 236 (=A-B, A just below 1.0): the
    // threshold is 2^-50 (A's binade), not 2^-49 (B's), so 7.8e-16 snaps and 9.99e-16 does not.
    let mut t = T::new();
    t.put("A1", 0.9999999999999999);
    t.put("B1", 1.0000000000000004);
    t.put("B2", 1.0000000000000007);
    t.put("B3", 1.0000000000000009);
    t.set("D1", "=A1-B1");
    t.set("D2", "=A1-B2");
    t.set("D3", "=A1-B3");
    assert_eq!(t.get("D1"), Value::Number(0.0));
    assert_eq!(t.get("D2"), Value::Number(0.0));
    assert_eq!(t.get("D3"), Value::Number(-9.992007221626409e-16));
}

#[test]
fn the_snap_leaves_error_and_text_operands_alone() {
    let mut t = T::new();
    t.put("B1", 1.0 + ULP1);
    t.set("A1", "=1/0");
    t.set("C1", "=A1-B1");
    assert_eq!(t.get("C1"), Value::Error(CellError::Div0));
    t.set("A2", "abc");
    t.set("C2", "=A2-B1");
    assert_eq!(t.get("C2"), Value::Error(CellError::Value));
    t.set("A3", "1"); // numeric text still converts, then the subtraction snaps like any other
    t.put("B3", 1.0);
    t.set("C3", "=A3-B3");
    assert_eq!(t.get("C3"), Value::Number(0.0));
}

// ---- the snap in a defined name's body (observed on Windows Excel 16.0.20430, name probe: 8 bodies x 12 positions) ----

impl T {
    fn name(&mut self, name: &str, body: &str) {
        self.wb.names.push(gridcraft_model::DefinedName {
            name: name.into(),
            scope: None,
            formula: body.into(),
            comment: String::new(),
            hidden: false,
            uid: Default::default(),
            legacy_grid: false,
        });
    }
}

#[test]
fn a_defined_name_is_a_formula_of_its_own_so_its_body_snaps_wherever_it_is_used() {
    let mut t = T::new();
    t.put("A1", 1.0);
    t.put("B1", 1.0 + ULP1);
    // (body, does Excel snap it?) Only the shape of the BODY matters, not where the name is used.
    let bodies = [
        ("N_sub", "Sheet1!$A$1-Sheet1!$B$1", true),
        ("N_par", "(Sheet1!$A$1-Sheet1!$B$1)", false),
        ("N_plus0", "Sheet1!$A$1-Sheet1!$B$1+0", false),
        ("N_sum", "SUM(Sheet1!$A$1,-Sheet1!$B$1)", true),
        ("N_neg", "-(Sheet1!$B$1-Sheet1!$A$1)", false),
        ("N_ref", "N_sub", true), // a name that is a name inherits it
        ("N_if", "IF(TRUE,Sheet1!$A$1-Sheet1!$B$1)", false),
        ("N_sumsub", "SUM(Sheet1!$A$1-Sheet1!$B$1)", false),
    ];
    for (name, body, _) in bodies {
        t.name(name, body);
    }
    // All 12 positions of the Excel probe.
    let uses = ["{n}", "{n}*1", "{n}+0", "0+{n}", "({n})", "-{n}", "+{n}", "SUM({n})", "IF(TRUE,{n})", "ABS({n})", "1*{n}", "{n}-0"];
    let mut row = 2;
    for (name, body, snaps) in bodies {
        for u in uses {
            let at = format!("D{row}");
            t.set(&at, &format!("={}", u.replace("{n}", name)));
            // Every body is -1 ulp (A1-B1) or exactly 0; a minus sign or ABS flips the residue.
            let flips = u.starts_with('-') || u.starts_with("ABS");
            let want = if snaps {
                0.0
            } else if flips {
                ULP1
            } else {
                -ULP1
            };
            assert_eq!(t.get(&at), Value::Number(want), "{u} over {name} = {body}");
            row += 1;
        }
    }
}

#[test]
fn excels_own_gap_shapes_from_lookup_shapes_xlsx() {
    // excel-evidence/request-3/files/lookup-shapes.xlsx, Sheet1!H15:H26: the gaps of 1, 4 and 7 ulps
    // snap to 0 as =Gap, =Gap*1 and =Gap+0; the gap of 8 ulps keeps its residue.
    let mut t = T::new();
    for (cell, v) in [("A1", 1.0000000000000002), ("A2", 1.0000000000000009), ("A3", 1.0000000000000016), ("A4", 1.0000000000000018)] {
        t.put(cell, v);
    }
    for (cell, v) in [("B1", 1.0), ("B2", 1.0), ("B3", 1.0), ("B4", 1.0)] {
        t.put(cell, v);
    }
    for (name, row) in [("Gap_1", 1), ("Gap_4", 2), ("Gap_7", 3), ("Gap_8", 4)] {
        t.name(name, &format!("Sheet1!$A${row}-Sheet1!$B${row}"));
    }
    let mut r = 10;
    for (name, residue) in [("Gap_1", 0.0), ("Gap_4", 0.0), ("Gap_7", 0.0), ("Gap_8", 1.7763568394002505e-15)] {
        for f in ["{n}", "{n}*1", "{n}+0"] {
            let at = format!("F{r}");
            t.set(&at, &format!("={}", f.replace("{n}", name)));
            assert_eq!(t.get(&at), Value::Number(residue), "{f} over {name}");
            r += 1;
        }
    }
}

#[test]
fn a_name_that_refers_to_a_range_still_refers_to_it() {
    // Only a reference answers these: ISREF, ROW and OFFSET over a name. Wrapping every name
    // body in value_root would turn the range into an array and fail all three.
    let mut t = T::new();
    t.put("A1", 1.0);
    t.put("A2", 2.0);
    t.put("B1", 3.0);
    t.put("B2", 4.0);
    t.name("Block", "Sheet1!$A$1:$B$2");
    t.set("D1", "=ISREF(Block)");
    t.set("D2", "=MIN(ROW(Block))");
    t.set("D3", "=SUM(OFFSET(Block,0,1))");
    assert_eq!(t.get("D1"), Value::Bool(true));
    assert_eq!(t.num("D2"), 1.0);
    assert_eq!(t.num("D3"), 7.0);
}

#[test]
fn a_name_whose_body_is_an_array_difference_snaps_element_wise() {
    // Observed on Windows Excel 16.0.20430 (review probe): INDEX(Arr,1)*1 and INDEX(Arr,2)*1 are 0 for Arr = A1:A2-B1:B2.
    let mut t = T::new();
    for (a, b) in [("A1", "B1"), ("A2", "B2")] {
        t.put(a, 1.0);
        t.put(b, 1.0 + ULP1);
    }
    t.name("Arr", "Sheet1!$A$1:$A$2-Sheet1!$B$1:$B$2");
    t.set("D1", "=INDEX(Arr,1)*1");
    t.set("D2", "=INDEX(Arr,2)*1");
    t.set("D3", "=SUM(Arr)");
    assert_eq!((t.get("D1"), t.get("D2")), (Value::Number(0.0), Value::Number(0.0)));
    assert_eq!(t.get("D3"), Value::Number(0.0));
}

#[test]
fn a_sheet_scoped_name_snaps_on_its_own_sheet() {
    // Observed on Windows Excel 16.0.20430 (review probe): a sheet-scoped Loc = S2!$A$1-S2!$B$1 gives 0 as =S2!Loc*1.
    let mut t = T::new();
    t.wb.sheets.push(std::sync::Arc::new(gridcraft_model::Sheet::new("S2")));
    t.wb.sheet_mut(1).unwrap().cells.set(c("A1"), Cell::value(Value::Number(1.0)));
    t.wb.sheet_mut(1).unwrap().cells.set(c("B1"), Cell::value(Value::Number(1.0 + ULP1)));
    t.wb.names.push(gridcraft_model::DefinedName {
        name: "Loc".into(),
        scope: Some(1),
        formula: "S2!$A$1-S2!$B$1".into(),
        comment: String::new(),
        hidden: false,
        uid: Default::default(),
        legacy_grid: false,
    });
    t.set("D1", "=S2!Loc*1");
    t.set("D2", "=S2!Loc");
    assert_eq!((t.get("D1"), t.get("D2")), (Value::Number(0.0), Value::Number(0.0)));
}

#[test]
fn recursive_names_stay_bounded_and_cost_the_same_depth_as_before_the_snap() {
    let mut t = T::new();
    // A name that refers to itself ends in the depth limit's #NUM!, not a stack overflow.
    t.name("Rec", "Rec-1");
    t.set("A1", "=Rec");
    assert_eq!(t.get("A1"), Value::Error(CellError::Num));
    // A long chain of names, each one `-0` over the last, runs out of depth at the same place as it did
    // before names were snapped (value_root must charge its own level, or each link would be cheaper
    // and a chain through cells could overflow the stack).
    t.name("Nm_0", "1");
    for i in 1..=250 {
        t.name(&format!("Nm_{i}"), &format!("Nm_{}-0", i - 1));
    }
    t.set("A2", "=Nm_250");
    assert_eq!(t.get("A2"), Value::Error(CellError::Num));
    t.set("A3", "=Nm_20");
    assert_eq!(t.get("A3"), Value::Number(1.0));
}

// ---- the snap in a LAMBDA body (observed on Windows Excel 16.0.20430, LAMBDA probe: 126 formulas) ----
// A LAMBDA body is a formula of its own, like a defined name's: Excel snaps it by the root rule in every
// context (named, inline, LET-bound, and under MAP, REDUCE, SCAN, MAKEARRAY, BYROW and BYCOL).

fn lambda_t() -> T {
    let mut t = T::new();
    t.put("A1", 1.0);
    t.put("B1", 1.0 + ULP1);
    t.put("A2", 1.0 + ULP1);
    t.put("B2", 1.0 + ULP1);
    t
}

#[test]
fn a_lambda_body_snaps_by_its_own_root_wherever_the_lambda_is_called() {
    let mut t = lambda_t();
    // (name, body, does Excel snap it?)
    let lambdas = [
        ("L_sub", "LAMBDA(x,y,x-y)", true),
        ("L_par", "LAMBDA(x,y,(x-y))", false),
        ("L_plus0", "LAMBDA(x,y,x-y+0)", false),
        ("L_sum", "LAMBDA(x,y,SUM(x,-y))", true),
        ("L_neg", "LAMBDA(x,y,-(y-x))", false),
        ("L_if", "LAMBDA(x,y,IF(TRUE,x-y))", false),
        ("L_sumsub", "LAMBDA(x,y,SUM(x-y))", false),
        ("L_let", "LAMBDA(x,y,LET(d,x-y,d))", false), // a LET inside the body does not snap
        ("L_letroot", "LAMBDA(x,y,LET(a,x,a-y))", false),
        ("L_ref", "LAMBDA(x,y,L_sub(x,y))", true), // a lambda that calls one inherits it
    ];
    for (name, body, _) in lambdas {
        t.name(name, body);
    }
    let uses = ["{c}", "{c}*1", "{c}+0", "0+{c}", "({c})", "-{c}", "SUM({c})", "IF(TRUE,{c})", "ABS({c})"];
    let mut row = 5;
    for (name, body, snaps) in lambdas {
        for u in uses {
            let at = format!("D{row}");
            t.set(&at, &format!("={}", u.replace("{c}", &format!("{name}(Sheet1!$A$1,Sheet1!$B$1)"))));
            let flips = u.starts_with('-') || u.starts_with("ABS");
            let want = if snaps {
                0.0
            } else if flips {
                ULP1
            } else {
                -ULP1
            };
            assert_eq!(t.get(&at), Value::Number(want), "{u} over {name} = {body}");
            row += 1;
        }
    }
}

#[test]
fn inline_and_let_bound_lambdas_snap_the_same_way() {
    let mut t = lambda_t();
    for (i, (f, snaps)) in [
        ("LAMBDA(x,y,x-y)(Sheet1!$A$1,Sheet1!$B$1)", true),
        ("LAMBDA(x,y,x-y)(Sheet1!$A$1,Sheet1!$B$1)*1", true),
        ("LAMBDA(x,y,(x-y))(Sheet1!$A$1,Sheet1!$B$1)", false),
        ("LAMBDA(x,y,x-y+0)(Sheet1!$A$1,Sheet1!$B$1)", false),
        ("LAMBDA(x,y,SUM(x,-y))(Sheet1!$A$1,Sheet1!$B$1)", true),
        ("LET(f,LAMBDA(x,y,x-y),f(Sheet1!$A$1,Sheet1!$B$1))", true),
        ("LET(f,LAMBDA(x,y,x-y),f(Sheet1!$A$1,Sheet1!$B$1))*1", true),
        ("LET(f,LAMBDA(x,y,(x-y)),f(Sheet1!$A$1,Sheet1!$B$1))", false),
    ]
    .into_iter()
    .enumerate()
    {
        let at = format!("D{}", i + 5);
        t.set(&at, &format!("={f}"));
        assert_eq!(t.get(&at), Value::Number(if snaps { 0.0 } else { -ULP1 }), "{f}");
    }
}

#[test]
fn higher_order_functions_snap_their_lambda_body() {
    let mut t = lambda_t();
    // The cell is INDEX(<result>,1,1), bare and times 1. A is (1, 1+ulp), B is (1+ulp, 1+ulp).
    let cases = [
        ("MAP(Sheet1!$A$1:$A$2,Sheet1!$B$1:$B$2,LAMBDA(x,y,{b}))", "x-y"),
        ("REDUCE(Sheet1!$A$1,Sheet1!$B$1,LAMBDA(x,y,{b}))", "x-y"),
        ("SCAN(Sheet1!$A$1,Sheet1!$B$1:$B$2,LAMBDA(x,y,{b}))", "x-y"),
        ("MAKEARRAY(1,1,LAMBDA(x,y,{b}))", "Sheet1!$A$1-Sheet1!$B$1"),
        ("BYROW(Sheet1!$A$1:$B$2,LAMBDA(r,{b}))", "INDEX(r,1,1)-INDEX(r,1,2)"),
        ("BYCOL(Sheet1!$A$1:$B$2,LAMBDA(r,{b}))", "INDEX(r,1,1)-INDEX(r,2,1)"),
    ];
    let mut row = 5;
    for (f, bare) in cases {
        for (b, snaps) in [(bare.to_string(), true), (format!("({bare})"), false)] {
            for u in ["INDEX({c},1,1)", "INDEX({c},1,1)*1"] {
                let at = format!("D{row}");
                let formula = u.replace("{c}", &f.replace("{b}", &b));
                t.set(&at, &format!("={formula}"));
                assert_eq!(t.get(&at), Value::Number(if snaps { 0.0 } else { -ULP1 }), "{formula}");
                row += 1;
            }
        }
    }
}

#[test]
fn a_lambda_body_that_returns_a_reference_still_returns_one() {
    // Observed on Windows Excel 16.0.20430 (review probe): a body that returns a reference is still a reference, so only an
    // add or subtract root takes the snapping path. ISREF and OFFSET need the reference; wrapping every
    // body in value_root would turn it into a value.
    let mut t = lambda_t();
    t.set("D5", "=ISREF(LAMBDA(x,x)(Sheet1!$A$1))");
    t.set("D6", "=ISREF(LAMBDA(x,IF(TRUE,x))(Sheet1!$A$1))");
    t.set("D7", "=ROW(LAMBDA(x,OFFSET(x,1,0))(Sheet1!$A$1))");
    assert_eq!(t.get("D5"), Value::Bool(true));
    assert_eq!(t.get("D6"), Value::Bool(true));
    assert_eq!(t.num("D7"), 2.0);
}

#[test]
fn nested_curried_and_closed_over_lambda_bodies_snap_by_the_root_of_the_inner_body() {
    // Observed on Windows Excel 16.0.20430 (review probe): each of these is exactly 0.
    let mut t = lambda_t();
    for (i, f) in [
        "LAMBDA(x,LAMBDA(y,x-y))(Sheet1!$A$1)(Sheet1!$B$1)",         // curried
        "LAMBDA(x,y,LAMBDA(p,q,p-q)(x,y))(Sheet1!$A$1,Sheet1!$B$1)", // a body that calls an inner lambda
        "LAMBDA(x,y,0+x-y)(Sheet1!$A$1,Sheet1!$B$1)",                // the end of 0+x-y snaps like =0+A-B
        "LET(a,Sheet1!$A$1,LAMBDA(y,a-y)(Sheet1!$B$1))",             // a closure over a LET variable
        "LAMBDA(x,y,x-y)(Sheet1!$A$1+0,Sheet1!$B$1+0)",
    ]
    .into_iter()
    .enumerate()
    {
        let at = format!("D{}", i + 5);
        t.set(&at, &format!("={f}"));
        assert_eq!(t.get(&at), Value::Number(0.0), "{f}");
    }
}

#[test]
fn a_lambda_body_uses_the_same_threshold_and_snaps_array_arguments_element_wise() {
    // Observed on Windows Excel 16.0.20430 (review probe): 7 ulps snap, 8 ulps keep the residue, inside a body as in a cell.
    let mut t = lambda_t();
    t.put("G1", 1.0);
    t.put("G2", 1.0 + 7.0 * ULP1);
    t.put("G3", 1.0 + 8.0 * ULP1);
    t.set("D5", "=LAMBDA(x,y,x-y)(Sheet1!$G$1,Sheet1!$G$2)");
    t.set("D6", "=LAMBDA(x,y,x-y)(Sheet1!$G$1,Sheet1!$G$3)");
    assert_eq!(t.get("D5"), Value::Number(0.0));
    assert_eq!(t.get("D6"), Value::Number(-8.0 * ULP1));
    // Array arguments: each element snaps by its own left operand (1 and 3 are different binades).
    t.put("E1", 1.0);
    t.put("E2", 3.0);
    t.put("F1", 1.0 + ULP1);
    t.put("F2", 3.0 + 2.0 * ULP1);
    t.set("D8", "=INDEX(LAMBDA(x,y,x-y)(Sheet1!$E$1:$E$2,Sheet1!$F$1:$F$2),1,1)");
    t.set("D9", "=INDEX(LAMBDA(x,y,x-y)(Sheet1!$E$1:$E$2,Sheet1!$F$1:$F$2),2,1)");
    assert_eq!(t.get("D8"), Value::Number(0.0));
    assert_eq!(t.get("D9"), Value::Number(0.0));
}

#[test]
fn a_lambda_that_calls_itself_ends_in_an_error_not_a_crash() {
    // Which error depends on where the depth runs out first (#CALC! or #NAME?); what matters is that
    // it ends. A recursion through cells is a separate, existing limit.
    let mut t = lambda_t();
    t.name("Loop", "LAMBDA(x,Loop(x)-1)");
    t.set("D5", "=Loop(1)");
    assert!(matches!(t.get("D5"), Value::Error(_)), "{:?}", t.get("D5"));
}

#[test]
fn trimrange() {
    let mut t = T::new();
    t.set("C3", "1");
    t.set("D5", "2");
    let cases = [
        ("J1", "=ROWS(TRIMRANGE(A1:F10))", 3.0),
        ("J2", "=COLUMNS(TRIMRANGE(A1:F10))", 2.0),
        ("J3", "=ROWS(TRIMRANGE(A1:F10,2))", 5.0),
        ("J4", "=ROWS(TRIMRANGE(A1:F10,1,0))", 8.0),
        ("J5", "=COLUMNS(TRIMRANGE(A1:F10,1,0))", 6.0),
        ("J6", "=ROWS(TRIMRANGE(A1:F10,0,0))", 10.0),
        ("J7", "=SUM(TRIMRANGE(C:C))", 1.0),
        ("J8", "=ROWS(TRIMRANGE(C:C))", 1.0),
        ("J9", "=ROWS(TRIMRANGE(C:C,2))", 3.0),
        ("J10", "=MIN(ROW(TRIMRANGE(A1:F10)))", 3.0),
        ("J11", "=COLUMNS(TRIMRANGE({1,2;3,4}))", 2.0),
    ];
    for (at, f, _) in cases {
        t.set(at, f);
    }
    for (at, f, want) in cases {
        assert_eq!(t.num(at), want, "{f}");
    }
    // The result spills as the trimmed block and follows edits.
    t.set("L1", "=TRIMRANGE(A1:F10)");
    assert_eq!((t.num("L1"), t.num("M3")), (1.0, 2.0));
    t.set("E6", "3");
    assert_eq!((t.num("J1"), t.num("J2")), (4.0, 3.0));
    // Errors: a bad trim code, nothing but blanks, several areas.
    t.set("K1", "=TRIMRANGE(A1:F10,4)");
    assert_eq!(t.get("K1"), Value::Error(CellError::Value));
    t.set("K2", "=TRIMRANGE(Q1:Q9)");
    assert_eq!(t.get("K2"), Value::Error(CellError::Calc));
    t.set("K3", "=TRIMRANGE((A1:B2,C3:D4))");
    assert_eq!(t.get("K3"), Value::Error(CellError::Value));
}

/// `formula` in AB1 over a small mixed sheet. The ranges in the cases below are cut from it:
///
/// ```text
///      A      B      C       E
///  1   1.5    10     =A1*4        (C1 is a formula cell inside the ranges)
///  2   2      TRUE           #DIV/0!   (E2 only when `error` is set)
///  3   text   3
///  4   -0.25
/// ```
fn aggregate_of(error: bool, formula: &str) -> Value {
    let mut t = T::new();
    for (at, v) in [("A1", "1.5"), ("A2", "2"), ("A3", "skipped"), ("A4", "-0.25"), ("B1", "10"), ("B2", "TRUE"), ("B3", "3"), ("C1", "=A1*4")] {
        t.set(at, v);
    }
    if error {
        t.set("E2", "#DIV/0!");
    }

    // AB1 is outside every range used, so the formula can't read itself.
    t.set("AB1", formula);
    t.get("AB1")
}

#[test]
fn sum_count_average_over_ranges() {
    // Text, booleans, blanks and a formula cell inside ranges; direct arguments; unions; whole
    // columns; blocks holding an error or nothing numeric. The expected values are what the
    // array path (the ranges copied into an array) gave before the ranges were folded in place,
    // so any difference is a change of behavior.
    let n = Value::Number;
    let e = Value::Error;

    // (formula written with SUM, error in E2?, [SUM, COUNT, AVERAGE] of that formula)
    #[rustfmt::skip]
    let cases: &[(&str, bool, [Value; 3])] = &[
        ("=SUM(A1:A1,B3)", false, [n(4.5), n(2.0), n(2.25)]),
        ("=SUM(A1:A1,B3)", true, [n(4.5), n(2.0), n(2.25)]),
        ("=SUM((A1:A2,B1:B3))", false, [n(16.5), n(4.0), n(4.125)]),
        ("=SUM((A1:A2,B1:B3))", true, [n(16.5), n(4.0), n(4.125)]),
        ("=SUM(A1:A4,B1:B3)", false, [n(16.25), n(5.0), n(3.25)]),
        ("=SUM(A1:A4,B1:B3)", true, [n(16.25), n(5.0), n(3.25)]),
        ("=SUM(A1:A4,\"x\")", false, [e(CellError::Value), n(3.0), e(CellError::Value)]),
        ("=SUM(A1:A4,\"x\")", true, [e(CellError::Value), n(3.0), e(CellError::Value)]),
        ("=SUM(A1:B4,5,\"7\",TRUE)", false, [n(29.25), n(8.0), n(3.65625)]),
        ("=SUM(A1:B4,5,\"7\",TRUE)", true, [n(29.25), n(8.0), n(3.65625)]),
        ("=SUM(A1:C4)+SUM(B1:B3)", false, [n(35.25), n(8.0), n(10.208333333333334)]),
        ("=SUM(A1:C4)+SUM(B1:B3)", true, [n(35.25), n(8.0), n(10.208333333333334)]),
        ("=SUM(A1:C4)", false, [n(22.25), n(6.0), n(3.7083333333333335)]),
        ("=SUM(A1:C4)", true, [n(22.25), n(6.0), n(3.7083333333333335)]),
        ("=SUM(A1:E4)", false, [n(22.25), n(6.0), n(3.7083333333333335)]),
        ("=SUM(A1:E4)", true, [e(CellError::Div0), n(6.0), e(CellError::Div0)]),
        ("=SUM(A1)", false, [n(1.5), n(1.0), n(1.5)]),
        ("=SUM(A1)", true, [n(1.5), n(1.0), n(1.5)]),
        ("=SUM(A3,B2)", false, [n(0.0), n(0.0), e(CellError::Div0)]),
        ("=SUM(A3,B2)", true, [n(0.0), n(0.0), e(CellError::Div0)]),
        ("=SUM(A:C)", false, [n(22.25), n(6.0), n(3.7083333333333335)]),
        ("=SUM(A:C)", true, [n(22.25), n(6.0), n(3.7083333333333335)]),
        ("=SUM(E1:E3)", false, [n(0.0), n(0.0), e(CellError::Div0)]),
        ("=SUM(E1:E3)", true, [e(CellError::Div0), n(0.0), e(CellError::Div0)]),
        ("=SUM(Z1:Z9)", false, [n(0.0), n(0.0), e(CellError::Div0)]),
        ("=SUM(Z1:Z9)", true, [n(0.0), n(0.0), e(CellError::Div0)]),
    ];

    for (formula, error, want) in cases {
        for (func, want) in ["SUM", "COUNT", "AVERAGE"].into_iter().zip(want) {
            // The same formula for each function: `SUM(` becomes `COUNT(` or `AVERAGE(`.
            let f = formula.replace("SUM", func);

            assert_eq!(&aggregate_of(*error, &f), want, "{f} (error in E2: {error})");
        }
    }
}

#[test]
fn sum_count_average_have_no_size_limit() {
    // One stored cell far down stretches the used range to 27 million cells (27 columns by a
    // million rows), past the 16M-cell limit of ranges copied into an array. Only two cells are
    // stored, so the sheet itself is tiny.
    for (func, want) in [("SUM", Value::Number(2.5)), ("COUNT", Value::Number(2.0)), ("AVERAGE", Value::Number(1.25))] {
        for range in ["A1:AA1000000", "A:AA"] {
            let mut t = T::new();
            t.set("A1", "1.5");
            t.set("Z1000000", "1");

            t.set("AB1", &format!("={func}({range})"));

            assert_eq!(t.get("AB1"), want, "{func}({range})");
        }
    }
}

#[test]
fn sum_count_average_over_spilled_values() {
    // A1 spills over A1:A3, so the block holds values that exist only as a spill (they have no
    // stored cell of their own). The host must not fold such a block in place: it falls back
    // to the array path, which sees the spill. Expected: 1 + 2 + 3 + 10.
    let mut t = T::new();
    t.set("A1", "=SEQUENCE(3)");
    t.set("A4", "10");

    for (f, want) in [("SUM", 16.0), ("COUNT", 4.0), ("AVERAGE", 4.0)] {
        t.set("C1", &format!("={f}(A1:A5)"));

        assert_eq!(t.num("C1"), want, "{f}");
    }
}

#[test]
fn aggregate_arguments_are_read_in_order() {
    // Volatile cells draw a random number each time they are calculated, so the order in which
    // the arguments are read decides which draw each one gets. `B1:B2` comes first, so B2 must
    // draw before the `RAND()` argument does. (Reading the plain `RAND()` first once gave
    // 7.9043 here.) The expected values are what the array path gave; they depend on the random
    // generator and its seed, and must be updated if either changes.
    let mut t = T::new();
    t.set("B1", "1");
    t.set("B2", "=RAND()*10");

    t.set("A1", "=SUM(B1:B2,RAND())");

    assert_eq!((t.num("A1"), t.num("B2")), (4.968520165759784, 3.3112028100185356));
}

#[test]
fn sum_count_average_follow_edits_inside_the_range() {
    // A range read in place must still count as a precedent of the formula: if it didn't, an
    // edit inside it would leave the formula showing a stale value. Each step below changes one
    // cell inside the range and checks all three functions; the last one changes a cell outside.
    for range in ["A1:A5", "A:A"] {
        let mut t = T::new();
        t.set("A1", "1");
        t.set("A3", "3");
        t.set("C1", &format!("=SUM({range})"));
        t.set("C2", &format!("=COUNT({range})"));
        t.set("C3", &format!("=AVERAGE({range})"));
        let all = |t: &T| (t.num("C1"), t.num("C2"), t.num("C3"));
        assert_eq!(all(&t), (4.0, 2.0, 2.0), "{range}");

        t.set("A1", "5");
        assert_eq!(all(&t), (8.0, 2.0, 4.0), "{range}: edit");

        t.set("A2", "10");
        assert_eq!(all(&t), (18.0, 3.0, 6.0), "{range}: fill a blank");

        t.set("A3", "text");
        assert_eq!(all(&t), (15.0, 2.0, 7.5), "{range}: number to text");

        t.set("A2", "");
        assert_eq!(all(&t), (5.0, 1.0, 5.0), "{range}: clear");

        t.set("A5", "=A1*2");
        assert_eq!(all(&t), (15.0, 2.0, 7.5), "{range}: formula in the range");

        t.set("A1", "1");
        assert_eq!(all(&t), (3.0, 2.0, 1.5), "{range}: its precedent changes");

        // A7 is inside the whole column A:A but outside A1:A5.
        t.set("A7", "100");
        let outside = if range == "A:A" { (103.0, 3.0, 103.0 / 3.0) } else { (3.0, 2.0, 1.5) };
        assert_eq!(all(&t), outside, "{range}: a cell outside the range");
    }
}

#[test]
fn visit_range_declines_when_a_formula_in_the_block_spills_into_it() {
    // The sheet: D1 = SEQUENCE(3) and D4 = 10, and D1 has not been calculated yet when the
    // block D1:D5 is read.
    let mut wb = Workbook::new();
    let sh = wb.sheet_mut(0).unwrap();
    sh.cells.set(c("D1"), Cell::formula(Formula::new("=SEQUENCE(3)")));
    sh.cells.set(c("D4"), Cell::value(Value::Number(10.0)));
    let block = gridcraft_core::RangeRef::parse("D1:D5").unwrap();

    // Reading the block calculates D1, which spills over D2:D3. A walk over the stored cells
    // would never see 2 and 3, so the host must decline and leave the block to `range_values`.
    // (`Calc` recalculates a pass that produced new spills, so final results are right either
    // way; only this direct call shows the host's contract.)
    let walked = crate::recalc::tests::probe_visit_range(&wb, &[("D1", "=SEQUENCE(3)")], block);

    assert_eq!(walked, None, "walked a block holding a spill it can't see");
}

/// Trim references evaluate as `TRIMRANGE(range, code, code)`.
#[test]
fn trim_references() {
    let mut t = T::new();
    t.set("C3", "1");
    t.set("D5", "2");
    t.set("A20", "5");
    t.set("A21", "6");
    let cases = [
        ("J1", "=ROWS(A1.:.F10)", "=ROWS(TRIMRANGE(A1:F10,3,3))", 3.0),
        ("J2", "=COLUMNS(A1.:.F10)", "=COLUMNS(TRIMRANGE(A1:F10,3,3))", 2.0),
        ("J3", "=ROWS(A1:.F10)", "=ROWS(TRIMRANGE(A1:F10,2,2))", 5.0),
        ("J4", "=COLUMNS(A1:.F10)", "=COLUMNS(TRIMRANGE(A1:F10,2,2))", 4.0),
        ("J5", "=ROWS(A1.:F10)", "=ROWS(TRIMRANGE(A1:F10,1,1))", 8.0),
        ("J6", "=MIN(ROW(A1.:F10))", "=MIN(ROW(TRIMRANGE(A1:F10,1,1)))", 3.0),
        ("J7", "=SUM(A:.A)", "=SUM(TRIMRANGE(A:A,2,2))", 11.0),
        ("J8", "=ROWS(A:.A)", "=ROWS(TRIMRANGE(A:A,2,2))", 21.0),
        ("J9", "=ROWS(A.:.A)", "=ROWS(TRIMRANGE(A:A,3,3))", 2.0),
        ("J10", "=ROWS(20.:.30)", "=ROWS(TRIMRANGE(20:30,3,3))", 2.0),
    ];
    for (at, f, _, _) in cases {
        t.set(at, f);
    }
    for (i, (at, f, same, want)) in cases.iter().enumerate() {
        assert_eq!(t.num(at), *want, "{f}");
        let k = format!("K{}", i + 1);
        t.set(&k, same);
        assert_eq!(t.num(&k), *want, "{same}");
    }
    // The trimmed block spills and follows edits to the full range.
    t.set("L1", "=C1.:.F10");
    assert_eq!((t.num("L1"), t.num("M3")), (1.0, 2.0));
    t.set("A22", "4");
    assert_eq!((t.num("J7"), t.num("J8")), (15.0, 22.0));
    // Nothing but blanks.
    t.set("K20", "=SUM(Q1:.Q9)");
    assert_eq!(t.get("K20"), Value::Error(CellError::Calc));
}

#[test]
fn bare_trim_name_calls_a_workbook_lambda() {
    let mut t = T::new();
    t.wb.names.push(gridcraft_model::DefinedName {
        name: "_TRO_ALL".into(),
        scope: None,
        formula: "LAMBDA(x,x+1)".into(),
        comment: String::new(),
        hidden: false,
        uid: Default::default(),
        legacy_grid: false,
    });
    t.calc.rebuild(&t.wb);
    t.set("A1", "=_TRO_ALL(41)");
    t.set("A2", "=FORMULATEXT(A1)");
    assert_eq!((t.get("A1"), t.get("A2")), (Value::number(42.0), Value::text("=_TRO_ALL(41)")));
}

#[test]
fn bare_trim_name_calls_a_let_lambda() {
    let mut t = T::new();
    t.set("A1", "=LET(_TRO_ALL,LAMBDA(x,x+1),_TRO_ALL(41))");
    assert_eq!(t.get("A1"), Value::number(42.0));
}

#[test]
fn bare_trim_name_is_unknown_and_prefixed_trim_still_evaluates() {
    let mut t = T::new();
    t.set("C3", "1");
    t.set("D5", "2");
    t.set("J1", "=ROWS(_xlfn._TRO_ALL(A1:E10))");
    t.set("J2", "=COLUMNS(_XlFn._tro_all(A1:E10))");
    t.set("J3", "=_TRO_ALL(41)");
    assert_eq!((t.num("J1"), t.num("J2")), (3.0, 2.0));
    assert_eq!(t.get("J3"), Value::Error(CellError::Name));
}

#[test]
fn lookup_of_an_empty_cell_stays_blank() {
    // #374: B1 (the value for key "k") is empty.
    let mut t = T::new();
    t.set("A1", "k");
    t.set("A2", "j");
    t.set("B2", "v");
    for (at, f, want) in [
        ("D2", "=\"x\"&VLOOKUP(\"k\",A1:B2,2,0)&\"y\"", Value::from("xy")),
        ("D3", "=CONCATENATE(\"x\",VLOOKUP(\"k\",A1:B2,2,0),\"y\")", Value::from("xy")),
        ("D4", "=ISBLANK(XLOOKUP(\"k\",A1:A2,B1:B2))", Value::Bool(true)),
        ("D5", "=\"x\"&XLOOKUP(\"k\",A1:A2,B1:B2)&\"y\"", Value::from("xy")),
        // A bare lookup still shows 0, like a reference to an empty cell.
        ("D8", "=VLOOKUP(\"k\",A1:B2,2,0)", Value::Number(0.0)),
        // Arithmetic still reads the blank as 0.
        ("D9", "=VLOOKUP(\"k\",A1:B2,2,0)+1", Value::Number(1.0)),
        // A blank lookup given as an argument is still given, not omitted.
        ("D10", "=FILTER(1,FALSE,VLOOKUP(\"k\",A1:B2,2,FALSE))", Value::Number(0.0)),
        ("D11", "=XLOOKUP(\"z\",A1:A2,B1:B2,VLOOKUP(\"k\",A1:B2,2,0))", Value::Number(0.0)),
        // The same holds per element when the call is lifted over an array of blank lookups.
        ("D12", "=CEILING.MATH(6.7,VLOOKUP(\"k\",A1:B2,2,0))", Value::Number(0.0)),
        ("D13", "=SUM(CEILING.MATH(6.7,VLOOKUP({\"k\",\"k\"},A1:B2,2,0)))", Value::Number(0.0)),
        ("D14", "=FLOOR.MATH(6.7,VLOOKUP(\"k\",A1:B2,2,0))", Value::Number(0.0)),
        ("D15", "=SUM(FLOOR.MATH(6.7,VLOOKUP({\"k\",\"k\"},A1:B2,2,0)))", Value::Number(0.0)),
    ] {
        t.set(at, f);
        assert_eq!(t.get(at), want, "{f}");
    }
}

#[test]
fn blank_lookup_values_match_excel_windows_observation() {
    // Excel 365 Windows 2609, build 16.0.20430.20032, black-box check 2026-10-13:
    // A1="k", B1 and A2 genuinely empty.
    // All three value lookups preserve blankness inside ISBLANK/concatenation.
    let mut t = T::new();
    t.set("A1", "k");
    for (at, f, want) in [
        ("D1", "=ISBLANK(VLOOKUP(\"k\",A1:B1,2,FALSE))", Value::Bool(true)),
        ("D2", "=ISBLANK(HLOOKUP(\"k\",A1:A2,2,FALSE))", Value::Bool(true)),
        ("D3", "=ISBLANK(LOOKUP(\"k\",A1:A1,B1:B1))", Value::Bool(true)),
        ("D4", "=\"x\"&HLOOKUP(\"k\",A1:A2,2,FALSE)&\"y\"", Value::from("xy")),
    ] {
        t.set(at, f);
        assert_eq!(t.get(at), want, "{f}");
    }
}

#[test]
fn cell_prefix_reports_the_alignment_of_text() {
    use gridcraft_model::{Alignment, HAlign, Style};
    let mut t = T::new();
    for (cell, input, align, want) in [
        ("A1", "label", HAlign::General, "'"),
        ("A2", "label", HAlign::Left, "'"),
        ("A3", "label", HAlign::Center, "^"),
        ("A4", "label", HAlign::Right, "\""),
        ("A5", "label", HAlign::Fill, "\\"),
        ("A6", "label", HAlign::Justify, ""),
        ("A7", "42", HAlign::Center, ""),
        ("A8", "=\"\"", HAlign::Center, ""),
        ("A9", "", HAlign::Center, ""),
        // Public Excel caches: a formula's text result has no label prefix, whatever its alignment.
        ("A10", "=\"label\"", HAlign::Center, ""),
        ("A11", "=A1", HAlign::General, ""),
    ] {
        t.set(cell, input);
        let id = t.wb.styles.intern(Style { align: Alignment { h: align, ..Default::default() }, ..Default::default() });
        t.wb.sheet_mut(0).unwrap().set_style(c(cell), id);
        t.set("B1", &format!("=CELL(\"prefix\",{cell})"));
        assert_eq!(t.get("B1"), Value::text(want), "{cell}");
    }
}

#[test]
fn blank_lookup_argument_matches_blank() {
    // Unlike MATCH, both a written blank (`XMATCH(, array)`) and a reference to a blank cell (B1)
    // are blank lookup values in XMATCH/XLOOKUP (Excel cached result for `XLOOKUP(,L:L,M:M,,1,2)`).
    let mut t = T::new();
    t.set("A1", "=XMATCH(,{0,1,3})");
    t.set("A2", "=XMATCH(B1,{0,1,3})");
    t.set("A3", "=XLOOKUP(,{0,1,3},{10,20,30})");
    t.set("A4", "=XLOOKUP(B1,{0,1,3},{10,20,30},\"none\")");
    assert_eq!(t.get("A1"), Value::Error(CellError::NA));
    assert_eq!(t.get("A2"), Value::Error(CellError::NA));
    assert_eq!(t.get("A3"), Value::Error(CellError::NA));
    assert_eq!(t.get("A4"), Value::from("none"));

    // With two range arguments XLOOKUP takes the reference-returning path and finds blank C3 -> D3.
    t.set("C1", "0");
    t.set("C2", "1");
    t.set("D1", "10");
    t.set("D2", "20");
    t.set("D3", "30");
    t.set("A5", "=CELL(\"address\",XLOOKUP(,C1:C3,D1:D3))");
    t.set("A6", "=CELL(\"address\",XLOOKUP(B1,C1:C3,D1:D3))");
    t.set("A7", "=XLOOKUP(B1,C1:C2,D1:D2,\"none\")");
    assert_eq!(t.get("A5"), Value::from("$D$3"));
    assert_eq!(t.get("A6"), Value::from("$D$3"));
    assert_eq!(t.get("A7"), Value::from("none"));
}

#[test]
fn cell_width_is_the_column_width_dialog_value_rounded() {
    // #735: Excel 365 values. Widths in px as `home.columnWidth {"chars"}` sets them
    // (chars * 7 + 5): 10.71 -> 80, 12 -> 89, 10.57 -> 79, 2.86 -> 25; B keeps the default 8.43 (64).
    let mut t = T::new();
    let sh = t.wb.sheet_mut(0).unwrap();
    for (col, px) in [(2, 80.0), (3, 89.0), (4, 79.0), (5, 25.0)] {
        sh.cols.insert(col, gridcraft_model::LineInfo { size: Some(px), ..Default::default() });
    }
    for (at, col) in [("H1", "B"), ("H2", "C"), ("H3", "D"), ("H4", "E"), ("H5", "F")] {
        t.set(at, &format!("=CELL(\"width\",{col}1)"));
    }
    assert_eq!([t.num("H1"), t.num("H2"), t.num("H3"), t.num("H4"), t.num("H5")], [8.0, 11.0, 12.0, 11.0, 3.0]);
}

#[test]
fn cell_width_uses_mac_geometry_for_explicit_and_inherited_columns() {
    // W1, W3 and W4: CELL rounds the displayed character width, not the model pixels.
    let mut t = T::new();
    let sh = t.wb.sheet_mut(0).unwrap();
    sh.geometry = gridcraft_model::Geometry::Mac { digit_pt: 6 };
    sh.default_col_width = sh.geometry.inherited_width_px(false, None, None);
    sh.cols.insert(1, gridcraft_model::LineInfo { size: Some(sh.geometry.stored_width_px(12.0)), ..Default::default() });
    t.set("A2", "=CELL(\"width\",A1)");
    t.set("B2", "=CELL(\"width\",B1)");
    assert_eq!([t.num("A2"), t.num("B2")], [10.0, 11.0]);
}

/// Expected results are Excel's, from Apache POI's `DGet.xls` (rows 46-49): a criteria cell holding
/// a formula under a label that names no field is evaluated for every record.
#[test]
fn database_functions_with_computed_criteria() {
    let mut t = T::new();
    let db = [
        ["name", "age", "size", "headgear", "glasses"],
        ["Huey", "6", "45", "cap~", "FALSE"],
        ["Dewey", "7", "fourty-six", "cap?", "FALSE"],
        ["Louie", "8", "47", "cap*", "FALSE"],
        ["Donald", "32", "70", "sailor's hat", "FALSE"],
        ["Scrooge", "62", "65", "top hat", "TRUE"],
    ];
    for (r, row) in db.iter().enumerate() {
        for (c, v) in row.iter().enumerate() {
            t.set(&format!("{}{}", ["F", "G", "H", "I", "J"][c], r + 2), v);
        }
    }
    t.set("G45", "7");
    let cases = [
        // Relative references are to the first record's row and move to each record's row;
        // `$G$45` stays put.
        ("G", "=G2<$G$45", "Dewey"),
        // Column labels stand for the record's fields.
        ("H", "=glasses=TRUE", "Scrooge"),
        ("I", "=age<7", "Huey"),
        ("J", "=size/7=10", "Donald"),
        // An absolute reference to a cell that is not the first record's.
        ("K", "=H3=$L$1", "Donald"),
    ];
    t.set("L1", "70");
    for (i, (col, formula, _)) in cases.iter().enumerate() {
        t.set(&format!("{col}46"), "Formula");
        t.set(&format!("{col}47"), formula);
        t.set(&format!("B{}", 46 + i), &format!("=DGET($F$2:$J$7,\"name\",{col}46:{col}47)"));
    }
    for (i, (_, formula, want)) in cases.iter().enumerate() {
        assert_eq!(t.get(&format!("B{}", 46 + i)), Value::text(*want), "{formula}");
    }
    // Every database function takes them, ANDed with the other criteria of their row.
    // Text sorts after numbers, so Dewey's "fourty-six" is > 40.
    t.set("L47", "=size>40");
    t.set("M46", "age");
    t.set("M47", ">6");
    t.set("B51", "=DCOUNT($F$2:$J$7,\"age\",I46:I47)");
    t.set("B52", "=DSUM($F$2:$J$7,\"age\",G46:G47)");
    t.set("B53", "=DCOUNTA($F$2:$J$7,\"name\",L46:M47)");
    assert_eq!(t.num("B51"), 1.0);
    assert_eq!(t.num("B52"), 7.0);
    assert_eq!(t.num("B53"), 4.0);
}

#[test]
fn offset_extreme_arguments_return_ref() {
    let wb = Workbook::new();
    for formula in [
        "=OFFSET(B2,1E300,0)",
        "=OFFSET(B2,0,1E300)",
        "=OFFSET(B2,0,0,1E300,1)",
        "=OFFSET(B2,0,0,1,1E300)",
        "=OFFSET(B2,-1E300,0)",
        "=OFFSET(B2,0,-1E300)",
        "=OFFSET(B2,0,0,-1E300,1)",
        "=OFFSET(B2,0,0,1,-1E300)",
        "=OFFSET(B2,1E300,0,-1E300,1)",
        "=OFFSET(B2,0,1E300,1,-1E300)",
        "=OFFSET(B2,-1E300,0,-1E300,1)",
    ] {
        assert_eq!(crate::evaluate(&wb, 0, c("D1"), formula), Value::Error(CellError::Ref), "{formula}");
    }
    for (formula, expected) in [
        ("=ROW(OFFSET(B2,1.9,0))", 3.0),
        ("=COLUMN(OFFSET(B2,0,-1.9))", 1.0),
        ("=ROWS(OFFSET(B2,0,0,-2,1))", 2.0),
        ("=COLUMNS(OFFSET(B2,0,0,1,-2))", 2.0),
        ("=ROWS(OFFSET(A1,0,0,1048576,1))", 1048576.0),
    ] {
        assert_eq!(crate::evaluate(&wb, 0, c("D1"), formula), Value::Number(expected), "{formula}");
    }
}

/// Sorting and ranking compare numbers exactly while `=` and COUNTIF compare them at 15
/// significant digits. Every expectation was observed in Excel 365 with these fixtures
/// (`=0.1+0.2` is 0.30000000000000004): 0.3 sorts first whatever the input order.
#[test]
fn sorts_and_ranks_compare_numbers_exactly() {
    let mut t = T::new();
    for (at, input) in [
        // The noisy value first, then the exact one first.
        ("A1", "=0.1+0.2"),
        ("B1", "e"),
        ("A2", "0.3"),
        ("B2", "t"),
        ("D1", "0.3"),
        ("E1", "t"),
        ("D2", "=0.1+0.2"),
        ("E2", "e"),
        ("G1", "=100+1E-14"),
        ("H1", "e"),
        ("G2", "100"),
        ("H2", "t"),
    ] {
        t.set(at, input);
    }
    let e = 0.1 + 0.2;
    let n = Value::Number;
    let s = |x: &str| Value::from(x);
    let cases: Vec<(&str, Value)> = vec![
        ("=A1=A2", Value::Bool(true)),
        ("=COUNTIF(A1:A2,0.3)", n(2.0)),
        ("=INDEX(SORT(A1:B2),1,2)", s("t")),
        ("=INDEX(SORT(D1:E2),1,2)", s("t")),
        ("=INDEX(SORT(A1:B2,1,-1),1,2)", s("e")),
        ("=INDEX(SORT(D1:E2,1,-1),1,2)", s("e")),
        ("=INDEX(SORT(G1:H2),1,2)", s("t")),
        ("=INDEX(SORT(G1:H2,1,-1),1,2)", s("e")),
        ("=INDEX(SORTBY(B1:B2,A1:A2),1,1)", s("t")),
        ("=INDEX(SORTBY(E1:E2,D1:D2),1,1)", s("t")),
        ("=INDEX(SORTBY(B1:B2,A1:A2,-1),1,1)", s("e")),
        ("=INDEX(SORTBY(E1:E2,D1:D2,-1),1,1)", s("e")),
        // Already exact: UNIQUE, RANK, LARGE/SMALL, MODE.
        ("=ROWS(UNIQUE(A1:A2))", n(2.0)),
        ("=RANK.EQ(0.3,A1:A2)", n(2.0)),
        ("=RANK.EQ(0.3,A1:A2,1)", n(1.0)),
        ("=RANK.AVG(0.3,A1:A2)", n(2.0)),
        ("=RANK.EQ(0.3,A1)", Value::Error(CellError::NA)),
        ("=LARGE(A1:A2,1)", n(e)),
        ("=SMALL(A1:A2,1)", n(0.3)),
        ("=MODE.SNGL(A1:A2,5)", Value::Error(CellError::NA)),
    ];
    let mut wrong = Vec::new();
    for (formula, expected) in cases {
        let got = crate::evaluate(&t.wb, 0, c("Z1"), formula);
        if got != expected {
            wrong.push(format!("{formula}: got {got:?}, Excel {expected:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// `@` intersects a reference with the formula's row (a column range) or column (a row range);
/// a 2D range both (circular when it includes the formula's cell); a range the formula does not
/// line up with gives #VALUE!. An array gives its top-left value. Legacy formulas read from files use it where Excel intersects implicitly.
#[test]
fn implicit_intersection_operator() {
    let mut t = T::new();
    for (at, v) in [("A1", "1"), ("A2", "2"), ("A3", "3"), ("A5", "4"), ("B5", "5"), ("C5", "6")] {
        t.set(at, v);
    }
    t.set("B2", "=TANH(@A1:A3)");
    t.set("B7", "=TANH(@A5:C5)");
    t.set("B3", "=@A1:C3");
    t.set("B9", "=@A1:A3");
    t.set("E9", "=@A5:C5");
    t.set("D1", "=@{7,8;9,10}");
    t.set("D2", "=@A2");
    t.set("D3", "=SUM(@A1:A3)");
    assert_eq!(t.num("B2"), 2f64.tanh());
    assert_eq!(t.num("B7"), 5f64.tanh());
    for at in ["B9", "E9"] {
        assert_eq!(t.get(at), Value::Error(CellError::Value), "{at}");
    }
    // A 2D range that includes the formula's own cell is a circular reference (Excel shows 0).
    assert_eq!(t.get("B3"), Value::Error(CellError::Circ));
    // From another sheet a 2D range intersects on both row and column; outside it is #VALUE!.
    t.wb.sheets.push(std::sync::Arc::new(gridcraft_model::Sheet::new("Other")));
    for (at, input) in [("B2", "=@Sheet1!A1:C3"), ("C1", "=@Sheet1!A1:C3"), ("B9", "=@Sheet1!A1:C3"), ("E2", "=@Sheet1!A1:C3")] {
        t.wb.sheet_mut(1).unwrap().cells.set(c(at), Cell::formula(Formula::new(input)));
    }
    t.calc.recalc_all(&mut t.wb);
    let other = |at: &str| t.wb.sheet(1).unwrap().value(c(at));
    assert_eq!(other("B2"), Value::Number(2f64.tanh())); // Sheet1!B2
    assert_eq!(other("C1"), Value::Number(0.0));
    assert_eq!(other("B9"), Value::Error(CellError::Value));
    assert_eq!(other("E2"), Value::Error(CellError::Value));
    assert_eq!(t.num("D1"), 7.0);
    assert_eq!(t.num("D2"), 2.0);
    assert_eq!(t.num("D3"), 3.0);
    // An array result shows its top-left value (T of a reference reads its top-left cell).
    t.set("A11", "x");
    t.set("C11", "y");
    t.set("E1", "=@T(A11:C11)");
    assert_eq!(t.get("E1"), Value::text("x"));
    // Without `@` (a dynamic-array formula) the same formula spills.
    t.set("F1", "=TANH(A1:A3)");
    assert_eq!((t.num("F1"), t.num("F2"), t.num("F3")), (1f64.tanh(), 2f64.tanh(), 3f64.tanh()));
}

/// "Set precision as displayed": results are rounded to their cell's format before they are
/// stored and before other formulas read them. Values observed in Excel (COM,
/// `Workbook.PrecisionAsDisplayed = True`) with the same synthetic formulas.
#[test]
fn precision_as_displayed_rounds_results_by_cell_format() {
    let fmt = |t: &mut T, at: &str, code: &str| {
        let id = t.wb.styles.intern(gridcraft_model::Style { num_fmt: gridcraft_model::NumFmt::new(code), ..Default::default() });
        t.wb.sheet_mut(0).unwrap().set_style(c(at), id);
    };
    let mut t = T::new();
    t.set("A1", "=-130+657.91");
    t.set("A2", "=A1*10");
    t.set("A3", "=A1/7");
    // Cross-cell: E2 rounds what it reads from E1; E1 itself (General) keeps full precision.
    t.set("E1", "=10/3");
    t.set("E2", "=E1");
    t.set("E3", "=E2*10");
    t.set("E4", "=E1*10");
    // A spill: each element takes the format of the cell it lands in.
    t.set("F1", "=SEQUENCE(3,1,0.123,0.111)");
    t.set("G4", "=SUM(F1:F3)");
    t.set("H1", "=TRUE");
    t.set("H2", "=\"1.5\"");
    // A conditional format rounds by the sign's section, not the one displayed: `[<1]0.00;0`
    // shows 2+1/3 as `2` but stores 2.33, and stores -10/3 as -3.
    t.set("J1", "=2+1/3");
    t.set("J2", "=-10/3");
    t.set("K1", "=J1*3");
    t.set("K2", "=J2*3");
    fmt(&mut t, "J1", "[<1]0.00;0");
    fmt(&mut t, "J2", "[<1]0.00;0");
    fmt(&mut t, "A1", "0");
    fmt(&mut t, "A3", "0.0000");
    fmt(&mut t, "E2", "0");
    fmt(&mut t, "F1", "0.0");
    fmt(&mut t, "F2", "0.0");
    fmt(&mut t, "H1", "0");
    fmt(&mut t, "H2", "0");
    // Off: formats don't change values.
    t.calc.recalc_all(&mut t.wb);
    assert_eq!(t.num("A1"), -130.0 + 657.91);
    assert_eq!(t.num("E2"), 10.0 / 3.0);
    t.wb.calc.precision_as_displayed = true;
    t.calc.recalc_all(&mut t.wb);
    assert_eq!((t.num("A1"), t.num("A2"), t.num("A3")), (528.0, 5280.0, 75.4286));
    assert_eq!((t.num("E1"), t.num("E2"), t.num("E3"), t.num("E4")), (10.0 / 3.0, 3.0, 30.0, 10.0 / 3.0 * 10.0));
    let sh = t.wb.sheet(0).unwrap();
    assert_eq!(
        (sh.value(c("F1")), sh.value(c("F2")), sh.value(c("F3"))),
        (Value::Number(0.1), Value::Number(0.2), Value::Number(0.123 + 0.111 * 2.0))
    );
    assert_eq!(t.num("G4"), 0.1 + 0.2 + (0.123 + 0.111 * 2.0));
    assert_eq!((t.num("J1"), t.num("J2"), t.num("K1"), t.num("K2")), (2.33, -3.0, 2.33 * 3.0, -9.0));
    // Booleans and text are left alone.
    assert_eq!((t.get("H1"), t.get("H2")), (Value::Bool(true), Value::from("1.5")));
    // An edit recalculates through the rounded values too.
    t.set("A1", "=-130+657.41");
    fmt(&mut t, "A1", "0");
    t.calc.cells_changed(&mut t.wb, &[(0, c("A1"))]);
    assert_eq!((t.num("A1"), t.num("A2")), (527.0, 5270.0));
    // Off again: a recalculation brings back full precision.
    t.wb.calc.precision_as_displayed = false;
    t.calc.recalc_all(&mut t.wb);
    assert_eq!(t.num("A2"), (-130.0 + 657.41) * 10.0);
}
#[test]
fn analysis_toolpak_value_params_reject_multi_cell_references() {
    // Excel 365 (observed): EOMONTH, WORKDAY, COUPDAYS, BIN2DEC... give #VALUE! for a reference to more
    // than one cell, however the reference is formed, and lift array constants and computed arrays.
    let mut t = T::new();
    for (a, v) in [
        ("A1", "45000"),
        ("A2", "45031"),
        ("A3", "45061"),
        ("B1", "1"),
        ("B2", "2"),
        ("B3", "3"),
        ("C2", "7"),
        ("F1", "1"),
        ("F2", "2"),
        ("F3", "11"),
    ] {
        t.set(a, v);
    }
    t.wb.names.push(gridcraft_model::DefinedName {
        name: "Dates".into(),
        scope: None,
        formula: "Sheet1!$A$1:$A$3".into(),
        comment: String::new(),
        hidden: false,
        uid: Default::default(),
        legacy_grid: false,
    });
    let value = Value::Error(CellError::Value);
    for f in [
        "=EOMONTH(A1:A3,1)",
        "=EOMONTH(A1,B1:B3)",
        "=EDATE(A1:A3,1)",
        "=SUMPRODUCT(EOMONTH(A1:A3,0))",
        "=EOMONTH(INDEX(A1:A3,0,1),0)",
        "=EOMONTH(OFFSET(A1,0,0,3,1),0)",
        "=EOMONTH(IF(TRUE,A1:A3),0)",
        "=EOMONTH(CHOOSE(1,A1:A3),0)",
        "=LET(x,A1:A3,EOMONTH(x,0))",
        "=EOMONTH(Dates,0)",
        "=EOMONTH((A1,A2),0)",
        "=EOMONTH(Z:Z,0)",
        "=EOMONTH(A1:INDEX(A1:A3,3),0)",
        "=WORKDAY(A1:A3,1)",
        "=NETWORKDAYS(A1,A3:A4)",
        "=YEARFRAC(A1,A3,B1:B2)",
        "=WEEKNUM(A1,B1:B3)",
        "=COUPDAYS(A1:A3,46000,2,0)",
        "=DISC(A1,46000,98,100,B1:B3)",
        "=BIN2DEC(B1:B3)",
        "=ISEVEN(B1:B3)",
    ] {
        t.set("H5", f);
        assert_eq!((t.get("H5"), t.get("H6")), (value.clone(), Value::Empty), "{f}");
        t.set("H5", "");
    }
    // One-cell references, intersections, @ and the range parameters are fine.
    for (f, want) in [
        ("=EOMONTH(A1:A1,0)", 45016.0),
        ("=EOMONTH(INDEX(A1:A3,2),0)", 45046.0),
        ("=EOMONTH(OFFSET(A1,0,0,1,1),0)", 45016.0),
        ("=EOMONTH(A1:A3 A2:C2,0)", 45046.0),
        ("=EOMONTH(@A1:A3,0)", 45046.0),
        ("=WORKDAY(A1,1,A1:A3)", 45001.0),
        ("=XNPV(0,B1:B3,A1:A3)", 6.0),
    ] {
        t.set("H2", f);
        assert_eq!(t.num("H2"), want, "{f}");
        t.set("H2", "");
    }
    // Arrays that aren't references lift; so does the WORKDAY.INTL/NETWORKDAYS.INTL weekend.
    for (f, below, right) in [
        ("=EOMONTH(A1:A3+0,0)", Value::Number(45046.0), Value::Empty),
        ("=EOMONTH(A1,{1,2})", Value::Empty, Value::Number(45077.0)),
        ("=EOMONTH(TRANSPOSE(A1:A3),0)", Value::Empty, Value::Number(45046.0)),
        ("=MAP(A1:A3,LAMBDA(x,EOMONTH(x,0)))", Value::Number(45046.0), Value::Empty),
        ("=NETWORKDAYS.INTL(A1,A3+30,F1:F3)", Value::Number(66.0), Value::Empty),
        ("=ISOWEEKNUM(A1:A3)", Value::Number(15.0), Value::Empty),
        // The rejected reference adds no shape: a 2x1 array of #VALUE!.
        ("=EOMONTH(A1:A3,{1;2})", value.clone(), Value::Empty),
    ] {
        t.set("H5", f);
        assert_eq!((t.get("H6"), t.get("I5")), (below, right), "{f}");
        t.set("H5", "");
    }
}
/// A formula reading one further down (or on a later sheet) is calculated on demand, inside the
/// formula that reads it. Chains of thousands of such formulas, common in financial models, used
/// to overflow the stack (or give `#CIRC!` past 2,000 levels); they now calculate in full.
#[test]
fn long_dependency_chains_against_row_order_calculate() {
    const N: u32 = 20_000;
    let mut t = T::new();
    {
        let sh = t.wb.sheet_mut(0).unwrap();
        for r in 1..N {
            sh.cells.set(c(&format!("A{r}")), Cell::formula(Formula::new(&format!("=A{}+1", r + 1))));
        }
        sh.cells.set(c(&format!("A{N}")), Cell::value(Value::Number(1.0)));
    }
    t.calc.recalc_all(&mut t.wb);
    assert_eq!(t.num("A1"), N as f64);
    assert_eq!(t.num("A2"), (N - 1) as f64);
    assert!(t.calc.circular.is_empty());
    // An edit at the far end recalculates the whole chain.
    t.set(&format!("A{N}"), "10");
    assert_eq!(t.num("A1"), (N + 9) as f64);
    assert!(t.calc.circular.is_empty());

    // Hopping between two sheets at every step, through a range read (SUM) as well.
    let mut t = T::new();
    t.wb.sheets.push(std::sync::Arc::new(gridcraft_model::Sheet::new("Data")));
    for r in 1..N {
        t.wb.sheet_mut(0).unwrap().cells.set(c(&format!("A{r}")), Cell::formula(Formula::new(&format!("=Data!A{r}+1"))));
        let next = format!("=SUM(Sheet1!A{}:A{})", r + 1, r + 1);
        t.wb.sheet_mut(1).unwrap().cells.set(c(&format!("A{r}")), Cell::formula(Formula::new(&next)));
    }
    t.wb.sheet_mut(0).unwrap().cells.set(c(&format!("A{N}")), Cell::value(Value::Number(0.0)));
    t.calc.recalc_all(&mut t.wb);
    assert_eq!(t.num("A1"), (N - 1) as f64);
    assert_eq!(t.wb.sheet(1).unwrap().value(c("A1")), Value::Number((N - 2) as f64));
    assert!(t.calc.circular.is_empty());
}

/// A loop longer than the on-demand nesting limit is still a circular reference (and still ends).
#[test]
fn long_circular_chain_is_circular() {
    const N: u32 = 5_000;
    let mut t = T::new();
    {
        let sh = t.wb.sheet_mut(0).unwrap();
        for r in 1..N {
            sh.cells.set(c(&format!("A{r}")), Cell::formula(Formula::new(&format!("=A{}+1", r + 1))));
        }
        sh.cells.set(c(&format!("A{N}")), Cell::formula(Formula::new("=A1+1")));
        sh.cells.set(c("B1"), Cell::formula(Formula::new("=1+2")));
    }
    t.calc.recalc_all(&mut t.wb);
    assert_eq!(t.get("A1"), Value::Error(CellError::Circ));
    assert_eq!(t.get(&format!("A{N}")), Value::Error(CellError::Circ));
    assert_eq!(t.num("B1"), 3.0);
    assert!(!t.calc.circular.is_empty());
    // Each formula is listed once at most.
    let mut seen = t.calc.circular.clone();
    seen.sort_by_key(|(s, c)| (*s, c.row, c.col));
    seen.dedup();
    assert_eq!(seen.len(), t.calc.circular.len());
    // With iterative calculation the loop settles to numbers instead (no hang, no crash).
    t.wb.calc.iterative = true;
    t.wb.calc.max_iterations = 3;
    t.calc.recalc_all(&mut t.wb);
    assert!(t.get("A1").as_f64().is_some());
}

/// A loop closing back into the middle of a chain deeper than the on-demand nesting limit is found
/// where calculating it in one go finds it: at the formula read while it was being calculated.
#[test]
fn deep_loop_is_found_where_it_closes() {
    let mut t = T::new();
    {
        let sh = t.wb.sheet_mut(0).unwrap();
        for r in 1..300 {
            sh.cells.set(c(&format!("A{r}")), Cell::formula(Formula::new(&format!("=A{}+1", r + 1))));
        }
        sh.cells.set(c("A300"), Cell::formula(Formula::new("=A30+1")));
        // Reads the loop through IFERROR, so its value shows where the loop was cut.
        sh.cells.set(c("B1"), Cell::formula(Formula::new("=IFERROR(A1,-1)")));
    }
    t.calc.recalc_all(&mut t.wb);
    assert_eq!(t.calc.circular, vec![(0, c("A30"))]);
    assert_eq!(t.get("A1"), Value::Error(CellError::Circ));
    assert_eq!(t.num("B1"), -1.0);
}

#[test]
fn large_bounded_references_keep_their_shape() {
    // D3:AZ400 is 19,502 cells, past the size where a block used to be cut to the used range
    // (which ends at column F here). Sliced that way it no longer lined up with the full-size
    // operands next to it. Expected values observed in Excel 365 on the same layout.
    let mut t = T::new();
    for (at, v) in [
        ("D1", "1"),
        ("E1", "2"),
        ("F1", "3"),
        ("A3", "1"),
        ("A4", "2"),
        ("A5", "1"),
        ("B3", "2"),
        ("B4", "3"),
        ("B5", "4"),
        ("D3", "10"),
        ("E3", "20"),
        ("F3", "30"),
        ("D4", "40"),
        ("E4", "50"),
        ("F4", "60"),
        ("D5", "70"),
        ("E5", "80"),
        ("F5", "90"),
    ] {
        t.set(at, v);
    }
    let cases = [
        ("=SUMPRODUCT(D3:AZ400*B3:B400,(A3:A400=1)*(D1:AZ1=2))", Value::Number(360.0)),
        ("=ROWS(D3:AZ400*1)", Value::Number(398.0)),
        ("=COLUMNS(D3:AZ400*1)", Value::Number(49.0)),
        ("=SUMPRODUCT(D3:AZ400,(A3:A400=1)*(D1:AZ1=2))", Value::Number(100.0)),
        ("=SUMPRODUCT(D3:AZ400+0,D3:AZ401)", Value::Error(CellError::Value)),
        ("=COUNTBLANK(D3:AZ400)", Value::Number(19493.0)),
        ("=SUMPRODUCT(--(D3:AZ400=\"\"))", Value::Number(19493.0)),
        ("=SUM(D3:AZ400*B3:B400)", Value::Number(1530.0)),
        ("=COLUMNS(TRANSPOSE(D3:AZ400))", Value::Number(398.0)),
        // Whole columns are still read up to the used range.
        ("=SUMPRODUCT((A:A=1)*B:B)", Value::Number(6.0)),
    ];
    for (i, (formula, want)) in cases.iter().enumerate() {
        let at = format!("C{}", 1001 + i);
        t.set(&at, formula);
        assert_eq!(&t.get(&at), want, "{formula}");
    }
}

#[test]
fn median_large_values_recalculate_dependents() {
    let mut t = T::new();
    t.set("A1", "1e308");
    t.set("A2", "1.6e308");
    t.set("B1", "=MEDIAN(A1:A2)");
    t.set("B2", "=AGGREGATE(12,0,A1:A2)");
    t.set("C1", "=B1/1e308");
    t.set("C2", "=B2/1e308");
    for cell in ["B1", "B2"] {
        assert!((t.num(cell) / 1e308 - 1.3).abs() < 1e-14);
    }
    for cell in ["C1", "C2"] {
        assert!((t.num(cell) - 1.3).abs() < 1e-14);
    }
    t.set("A2", "-1e308");
    for cell in ["B1", "B2", "C1", "C2"] {
        assert_eq!(t.num(cell), 0.0);
    }
    t.set("A1", "-1.6e308");
    for cell in ["B1", "B2"] {
        assert!((t.num(cell) / 1e308 + 1.3).abs() < 1e-14);
    }
    for cell in ["C1", "C2"] {
        assert!((t.num(cell) + 1.3).abs() < 1e-14);
    }
}

/// #2183: `INDEX(…):INDEX(…):…` used to re-walk each operand of the left-associative range chain,
/// costing 2^k for k operands (28 took 40 s; 60 would take millennia), on open and on every edit.
#[test]
fn range_operator_chain_precedents_are_linear() {
    let operands: Vec<String> = (1..=60).map(|i| format!("INDEX(A{i},1)")).collect();
    let src = format!("=SUM({})", operands.join(":"));
    let e = gridcraft_formula::parse(&src).unwrap();
    let wb = Workbook::new();
    // With the old 2^k walk this call would never return; #2183 asks for under 100 ms.
    #[allow(clippy::disallowed_methods)] // a native test: the clock is there
    let t0 = std::time::Instant::now();
    let (areas, dynamic) = crate::eval::precedents(&wb, 0, &e);
    let took = t0.elapsed();
    assert!(took < std::time::Duration::from_millis(100), "precedents took {took:?}");
    assert!(!dynamic);
    // The chain covers A1:A60, not only the 60 cells named in it.
    let whole = gridcraft_core::RangeRef::new(c("A1"), c("A60"));
    assert!(areas.iter().any(|a| a.sheet == 0 && a.range == whole), "{areas:?}");
    // Each node is visited once: 60 references plus one box per range operator.
    assert!(areas.len() < 200, "{} areas", areas.len());

    // Through the recalculation engine: setting it finishes and editing a cell in the box recalculates.
    let mut t = T::new();
    for i in 1..=60 {
        t.set(&format!("A{i}"), "1");
    }
    t.set("B1", &src);
    assert_eq!(t.num("B1"), 60.0);
    t.set("A30", "5");
    assert_eq!(t.num("B1"), 64.0);
}

/// A chained range of plain references (`A1:B2:C3`, which the parser can't fold into one
/// reference) covers their bounding box, as the evaluator expands it: an edit inside the box but
/// outside each operand still recalculates.
#[test]
fn chained_plain_range_precedents_cover_the_bounding_box() {
    let e = gridcraft_formula::parse("=SUM(A1:B2:C3)").unwrap();
    let (areas, dynamic) = crate::eval::precedents(&Workbook::new(), 0, &e);
    assert!(!dynamic);
    let whole = gridcraft_core::RangeRef::new(c("A1"), c("C3"));
    assert!(areas.iter().any(|a| a.sheet == 0 && a.range == whole), "{areas:?}");

    let mut t = T::new();
    t.set("A1", "1");
    t.set("E1", "=SUM(A1:B2:C3)");
    assert_eq!(t.num("E1"), 1.0);
    t.set("C1", "4");
    assert_eq!(t.num("E1"), 5.0);
}

/// `precedents` walks with an explicit stack: an expression nested deeper than any formula
/// within the length limit can build still finds its references, on a small stack.
#[test]
fn precedents_of_deep_nesting_do_not_recurse() {
    let (areas, dynamic) = std::thread::Builder::new()
        .stack_size(256 * 1024)
        .spawn(|| {
            let mut e = gridcraft_formula::parse("=A1").unwrap();
            for _ in 0..10_000 {
                e = gridcraft_formula::Expr::Paren(Box::new(e));
            }
            let found = crate::eval::precedents(&Workbook::new(), 0, &e);
            // Dropping the deep tree recurses; leak it so only `precedents` is under test.
            std::mem::forget(e);
            found
        })
        .unwrap()
        .join()
        .unwrap();
    assert!(!dynamic);
    assert_eq!(areas.len(), 1);
    // Shallow nesting stays static.
    let e = gridcraft_formula::parse("=((((A1))))").unwrap();
    let (areas, dynamic) = crate::eval::precedents(&Workbook::new(), 0, &e);
    assert!(!dynamic);
    assert_eq!(areas.len(), 1);
}

#[test]
fn cell_filename_names_the_workbook_file() {
    // Excel returns `<folder>/[<file>]<sheet>`, and the classic sheet-name formula splits it on
    // the `]`; an empty string broke that formula in every German workbook that used it (#1489).
    let dir = std::path::Path::new("books");
    let mut t = T::new();
    t.wb.sheet_mut(0).unwrap().name = "Info".into();

    // No file yet: empty, as in a workbook Excel has never saved.
    t.set("A1", "1");
    t.set("B1", "=CELL(\"filename\",A1)");
    assert_eq!(t.get("B1"), Value::from(""));

    t.wb.source_path = Some(dir.join("gc_cell_info_de.xlsx"));
    t.calc = Calc::new();
    let expect = dir.join("[gc_cell_info_de.xlsx]Info").to_string_lossy().into_owned();

    t.set("B2", "=CELL(\"filename\",A1)");
    assert_eq!(t.get("B2"), Value::from(expect.as_str()));

    // The two formulas from the report: the sheet name, and the test that the `]` is there.
    t.set("B3", "=MID(CELL(\"filename\",A1),FIND(\"]\",CELL(\"filename\",A1))+1,31)");
    assert_eq!(t.get("B3"), Value::from("Info"), "the sheet-name formula");
    t.set("B4", "=ISNUMBER(FIND(\"]\",CELL(\"filename\",A1)))");
    assert_eq!(t.get("B4"), Value::Bool(true));
    // The sheet is the one the reference is on, not the active one.
    t.wb.sheets.push(std::sync::Arc::new(gridcraft_model::Sheet::new("Second")));
    t.set("B6", "=CELL(\"filename\",Second!A1)");
    assert_eq!(t.get("B6"), Value::from(dir.join("[gc_cell_info_de.xlsx]Second").to_string_lossy().into_owned().as_str()));

    // A workbook that arrived as bytes knows its name but no folder: still splittable.
    t.wb.source_path = Some(std::path::PathBuf::from("Book.xlsx"));
    t.calc = Calc::new();
    t.set("B7", "=CELL(\"filename\",A1)");
    assert_eq!(t.get("B7"), Value::from("[Book.xlsx]Info"));
}

#[test]
fn n_lifts_over_a_computed_array_but_reads_the_first_cell_of_a_range() {
    let mut t = T::new();
    t.set("B1", "0");
    t.set("B2", "23850");
    t.set("D2", "10%");
    t.set("D3", "12%");
    t.set("F1", "50000");
    t.set("H1", "=SUMPRODUCT(D2:D3-D1:D2,F1-B1:B2,N(F1>B1:B2))");
    assert!((t.num("H1") - 5523.0).abs() < 1e-9, "{:?}", t.get("H1"));
    t.set("H2", "=SUMPRODUCT(N(B1:B2>0))");
    assert_eq!(t.num("H2"), 1.0);
    // A spill of N(D2:D3) would also show 10% in H3; summing it tells the two apart.
    t.set("H3", "=SUM(N(D2:D3))");
    assert!((t.num("H3") - 0.1).abs() < 1e-12, "{:?}", t.get("H3"));
}

#[test]
fn a_dynamic_array_of_one_value_still_anchors_a_spill() {
    // In Excel a dynamic-array formula anchors a spill range even while its result is a single
    // value, so `C1#` is the 1 x 1 range and ROWS/SUM/COUNT of it work. GridCraft gave #REF!
    // (and COUNT 0), so every formula counting a filtered list broke the moment the list had
    // exactly one entry (#1491). Values and cells follow the reported fixture.
    let mut t = T::new();
    for i in 1..=5 {
        t.set(&format!("A{i}"), &i.to_string());
        t.set(&format!("B{i}"), "7");
    }
    t.set("C1", "=FILTER(A1:A5,A1:A5>4)");
    t.set("C3", "=SORT(FILTER(A1:A5,A1:A5=3))");
    t.set("C5", "=UNIQUE(B1:B5)");
    // Control: the same FILTER matching two rows, which worked before.
    t.set("C9", "=FILTER(A1:A5,A1:A5>3)");

    t.set("E1", "=ROWS(C1#)");
    t.set("E2", "=SUM(C1#)");
    t.set("E3", "=ROWS(C3#)");
    t.set("E5", "=COUNT(C5#)");
    t.set("E9", "=ROWS(C9#)");
    assert_eq!(t.get("E1"), Value::from(1.0));
    assert_eq!(t.get("E2"), Value::from(5.0));
    assert_eq!(t.get("E3"), Value::from(1.0));
    assert_eq!(t.get("E5"), Value::from(1.0));
    assert_eq!(t.get("E9"), Value::from(2.0), "a spilling array is unchanged");

    // The anchors still show their first value, as they did.
    assert_eq!(t.get("C1"), Value::from(5.0));
    assert_eq!(t.get("C5"), Value::from(7.0));

    // A formula whose result is a scalar never becomes an anchor: `#` on it is still #REF!.
    t.set("D1", "=1+1");
    t.set("E11", "=ROWS(D1#)");
    assert_eq!(t.get("E11"), Value::Error(CellError::Ref));
}

#[test]
fn text_before_after_empty_instance_defaults_to_one() {
    let mut t = T::new();
    t.set("A1", "=TEXTBEFORE(\"Little Red Riding Hood\",\"red\",,1)");
    assert_eq!(t.get("A1"), Value::Text("Little ".into()));
    t.set("A2", "=TEXTAFTER(\"a-b\",\"-\",,,,\"nf\")");
    assert_eq!(t.get("A2"), Value::Text("b".into()));
    t.set("A3", "=TEXTAFTER(\"a-b\",\"x\",,,,\"nf\")");
    assert_eq!(t.get("A3"), Value::Text("nf".into()));
    t.set("A4", "=TEXTBEFORE(\"a-b\",\"-\",0)");
    assert_eq!(t.get("A4"), Value::Error(CellError::Value));
}

/// SUMPRODUCT reads a one-cell reference as an array, written with two corners or one, so text
/// there is 0: Excel 16.114 calculates `SUMPRODUCT(A1,B1)`, `SUMPRODUCT(A1:A1,B1:B1)` and
/// `SUMPRODUCT(A1:A1,B1)` over the text "4" (a formula's or typed) and 2 as 0, and
/// `SUMPRODUCT(B1:B1,B1)` as 4.
#[test]
fn sumproduct_reads_a_one_cell_reference_as_an_array() {
    let mut t = T::new();
    t.set("A1", "=\"4\"");
    t.set("B1", "2");
    t.set("A2", "'4");
    t.set("C1", "=SUMPRODUCT(A1:A1,B1:B1)");
    t.set("C2", "=SUMPRODUCT(A1,B1)");
    t.set("C3", "=SUMPRODUCT(B1:B1,B1)");
    t.set("C4", "=SUMPRODUCT(A2,B1)");
    t.set("C5", "=SUMPRODUCT(A2:A2,B1)");
    for at in ["C1", "C2", "C4", "C5"] {
        assert_eq!(t.get(at), Value::Number(0.0), "{at}");
    }
    assert_eq!(t.get("C3"), Value::Number(4.0));
}

#[test]
fn loan_schedule_residue_keeps_excels_sign() {
    // A synthetic monthly loan schedule: interest on the opening balance, principal = PMT - interest,
    // each later period guarded by IF(p - SUM(principal so far) > 0, ...). After the 12th payment
    // Excel is left with 2^-30 > 0, so it takes a 13th, tiny-interest period. That last bit comes
    // from PMT; the old (1 + rate)^nper form left -2.8e-8 and returned "" instead.
    let mut t = T::new();
    t.set("B1", "4653300");
    t.set("B2", "1");
    t.set("B3", "0.141");
    let col = |i: u8| char::from(b'A' + i).to_string();
    t.set("C8", "=$B$1*($B$3/12)");
    t.set("C7", "=PMT($B$3/12,$B$2*12,-$B$1)-C8");
    t.set("D8", "=($B1-C7)*($B$3/12)");
    t.set("D7", "=PMT($B$3/12,$B$2*12,-$B$1)-D8");
    for i in 4..16 {
        let (c, p) = (col(i), col(i - 1));
        t.set(&format!("{c}8"), &format!("=IF($B1-SUM($C7:{p}7)>0,($B1-SUM($C7:{p}7))*($B$3/12),\"\")"));
        t.set(&format!("{c}7"), &format!("=IF($B1-SUM($C7:{p}7)>0,PMT($B$3/12,$B$2*12,-$B$1)-{c}8,\"\")"));
    }
    t.set("N4", "=IF($B$1-SUM($C7:N7)>0,$B$1-SUM($C7:N7),\"\")");
    // Excel's values (Value2) for the same synthetic inputs.
    // The leftover (2^-30 in Excel) is 12 payments' worth of rounding, so a one-ULP libm difference
    // moves it by as much as its own size: only its sign is checked, and the 13th period must exist.
    for cell in ["N4", "O8"] {
        let value = t.get(cell);
        assert!(matches!(value, Value::Number(x) if x > 0.0 && x < 1e-6), "{cell}: {value:?}");
    }
    let value = t.get("O7");
    assert!(matches!(value, Value::Number(x) if (x - 418025.37230211904).abs() < 1e-3), "O7: {value:?}");
    assert_eq!(t.get("P7"), Value::Text("".into()));
}

#[test]
fn concat_operator_cuts_at_the_cell_limit() {
    // Excel: LEN(REPT("x",20000)&REPT("x",20000)) is 32767, and REPT("x",32767)&"y" is 32767.
    let mut t = T::new();
    t.set("A1", "=LEN(REPT(\"x\",20000)&REPT(\"x\",20000))");
    t.set("A2", "=LEN(REPT(\"x\",32767)&\"y\")");
    t.set("A3", "=LEN(\"é\"&REPT(\"é\",32767))");
    t.set("A4", "=LEN(REPT(UNICHAR(128512),16383)&\"x\")");
    t.set("A5", "=LEN(REPT(UNICHAR(128512),16384))");
    assert_eq!((t.num("A1"), t.num("A2"), t.num("A3"), t.num("A4")), (32767.0, 32767.0, 32767.0, 16384.0));
    assert_eq!(t.get("A5"), Value::Error(CellError::Value));
}

#[test]
fn clearing_a_cell_unblocks_the_arrays_above_and_left_of_it() {
    let mut t = T::new();
    for r in 1..=50 {
        t.set(&format!("D{r}"), &format!("={r}*2"));
    }
    t.set("B2", "7");
    t.set("B1", "=SEQUENCE(3)");
    t.set("C1", "=SEQUENCE(1,3)");
    t.set("A20", "=B1+1");
    assert_eq!(t.get("B1"), Value::Error(CellError::Spill));
    assert_eq!(t.get("A20"), Value::Error(CellError::Spill));
    // Emptied: the array above it spills.
    t.wb.sheet_mut(0).unwrap().cells.remove(c("B2"));
    t.calc.cells_changed(&mut t.wb, &[(0, c("B2"))]);
    assert_eq!(t.num("B3"), 3.0);
    assert_eq!(t.num("A20"), 2.0);
    // Typing over the area blocks it again; far from it, nothing is disturbed.
    t.set("B3", "9");
    assert_eq!(t.get("B1"), Value::Error(CellError::Spill));
    t.set("D50", "1");
    assert_eq!(t.get("B1"), Value::Error(CellError::Spill));
    assert_eq!(t.num("D49"), 98.0);
    // Clearing it again frees the array.
    t.set("B3", "");
    assert_eq!(t.num("B3"), 3.0);
}

/// A sheet with `#SPILL!` cells in rows 0..64, columns 100..16384 (as blocked arrays leave), none
/// near column A.
fn spill_error_field() -> T {
    let mut t = T::new();
    let sh = t.wb.sheet_mut(0).unwrap();
    for r in 0..64 {
        for col in 100..16_384 {
            sh.cells.set(CellRef::new(r, col), Cell::value(Value::Error(CellError::Spill)));
        }
    }
    t.calc.recalc_all(&mut t.wb);
    t
}

#[test]
fn an_edit_far_left_of_many_spill_errors_does_not_disturb_them() {
    let mut t = spill_error_field();
    t.set("A65", "5");
    assert_eq!(t.num("A65"), 5.0);
    assert_eq!(t.get("CW1"), Value::Error(CellError::Spill));
    assert_eq!(t.get("XFD64"), Value::Error(CellError::Spill));
    // A blocked formula inside the window is still found when a cell to its right is cleared.
    t.set("DA66", "7");
    t.set("CZ66", "=SEQUENCE(1,3)");
    assert_eq!(t.get("CZ66"), Value::Error(CellError::Spill));
    t.wb.sheet_mut(0).unwrap().cells.remove(c("DA66"));
    t.calc.cells_changed(&mut t.wb, &[(0, c("DA66"))]);
    assert_eq!(t.num("DA66"), 2.0);
}

/// Probe: single-cell edits in column A below a block of `#SPILL!` cells to its right.
/// `cargo test -p gridcraft-calc --release -- --ignored --nocapture spill_error_field_probe`
#[test]
#[ignore]
#[allow(clippy::disallowed_methods)]
fn spill_error_field_probe() {
    let mut t = spill_error_field();
    let mut best = std::time::Duration::MAX;
    for i in 0..9 {
        let start = std::time::Instant::now();
        for _ in 0..100 {
            t.set("A65", &format!("{i}"));
        }
        best = best.min(start.elapsed());
    }
    eprintln!("100 edits of A65 beside 1,040,000 spill errors: best of 9 = {best:?}");
}

/// A full-height column spill (inside the 10,000,000-cell cap) and a paste of 17 cells elsewhere:
/// the paste must not register the spill's 65,536 blocks, and a paste over the spill must still
/// block it.
fn tall_spill_book() -> T {
    let mut t = T::new();
    t.set("A1", "=SEQUENCE(1048576)");
    t.calc.recalc_all(&mut t.wb);
    assert_eq!(t.num("A1048576"), 1_048_576.0);
    t
}

fn paste_into(t: &mut T, cells: &[(u32, u32)]) {
    let changed: Vec<(usize, CellRef)> = cells.iter().map(|&(r, c)| (0, CellRef::new(r, c))).collect();
    for k in &changed {
        t.wb.sheet_mut(0).unwrap().cells.set(k.1, Cell::value(Value::Number(1.0)));
    }
    t.calc.cells_changed(&mut t.wb, &changed);
}

#[test]
fn a_paste_beside_a_tall_spill_leaves_it_alone_and_one_over_it_blocks_it() {
    let mut t = tall_spill_book();
    let beside: Vec<(u32, u32)> = (0..17).map(|i| (i, 5)).collect();
    paste_into(&mut t, &beside);
    assert_eq!(t.num("A1048576"), 1_048_576.0);
    let over: Vec<(u32, u32)> = (0..17).map(|i| (500_000 + i, if i == 9 { 0 } else { 5 })).collect();
    paste_into(&mut t, &over);
    assert_eq!(t.get("A1"), Value::Error(CellError::Spill));
}

/// Probe: `cells_changed` for a 17-cell paste in column F beside the tall spill.
/// `cargo test -p gridcraft-calc --release -- --ignored --nocapture tall_spill_paste_probe`
#[test]
#[ignore]
#[allow(clippy::disallowed_methods)]
fn tall_spill_paste_probe() {
    let mut t = tall_spill_book();
    let mut best = std::time::Duration::MAX;
    for round in 0..9u32 {
        let beside: Vec<(u32, u32)> = (0..17).map(|i| (round * 20 + i, 5)).collect();
        let start = std::time::Instant::now();
        paste_into(&mut t, &beside);
        best = best.min(start.elapsed());
    }
    eprintln!("tall spill, 17-cell paste beside it: best of 9 = {best:?}");
}

#[test]
fn many_spills_are_read_and_blocked_by_a_paste() {
    let mut t = T::new();
    // 40 arrays of 3 rows side by side in rows 1-3, and a reader of a range over two of them.
    for i in 0..40u32 {
        let anchor = CellRef::new(0, 2 * i);
        t.wb.sheet_mut(0).unwrap().cells.set(anchor, Cell::formula(Formula::new(&format!("=SEQUENCE(3,1,{})", 10 * i))));
    }
    t.set("A10", "=SUM(C1:F3)");
    t.set("A12", "=COUNT(C1:F3)");
    t.set("A11", "=C2*1");
    t.calc.recalc_all(&mut t.wb);
    assert_eq!(t.num("A10"), (10 + 11 + 12 + 20 + 21 + 22) as f64);
    assert_eq!(t.num("A11"), 11.0);
    assert_eq!(t.num("A12"), 6.0);
    // Pasting 20 cells (more than one spill's width worth, so the changed set is indexed) over
    // the second row of every other array blocks those arrays; the rest are unchanged.
    let changed: Vec<(usize, CellRef)> = (0..20u32).map(|i| (0, CellRef::new(1, 4 * i))).collect();
    for k in &changed {
        t.wb.sheet_mut(0).unwrap().cells.set(k.1, Cell::value(Value::Number(1.0)));
    }
    t.calc.cells_changed(&mut t.wb, &changed);
    assert_eq!(t.get("E1"), Value::Error(CellError::Spill));
    assert_eq!(t.get("C1"), Value::Number(10.0));
    assert_eq!(t.get("G2"), Value::Number(31.0));
    assert_eq!(t.get("A10"), Value::Error(CellError::Spill));
    assert_eq!(t.num("A12"), 4.0);
}

#[test]
fn a_paste_over_small_and_tall_spills_blocks_those_it_touches() {
    let mut t = T::new();
    for i in 0..40u32 {
        t.wb.sheet_mut(0).unwrap().cells.set(CellRef::new(0, 2 * i), Cell::formula(Formula::new("=SEQUENCE(3)")));
    }
    t.wb.sheet_mut(0).unwrap().cells.set(CellRef::new(0, 200), Cell::formula(Formula::new("=SEQUENCE(1048576)")));
    t.calc.recalc_all(&mut t.wb);
    // 20 cells: the middle row of the small arrays in columns 0, 8, 16 ... 72 (columns 80 and up hit
    // nothing), and one deep inside the tall one.
    let mut cells: Vec<(u32, u32)> = (0..19u32).map(|i| (1, 8 * i)).collect();
    cells.push((700_000, 200));
    paste_into(&mut t, &cells);
    assert_eq!(t.get("A1"), Value::Error(CellError::Spill));
    assert_eq!(t.get("GS1"), Value::Error(CellError::Spill));
    assert_eq!(t.num("C1"), 1.0);
    assert_eq!(t.num("C3"), 3.0);
    assert_eq!(t.get("I1"), Value::Error(CellError::Spill));
    assert_eq!(t.num("E3"), 3.0);
}

#[test]
fn a_big_paste_on_one_sheet_and_one_cell_over_many_spills_on_another() {
    let mut t = T::new();
    t.wb.sheets.push(std::sync::Arc::new(gridcraft_model::Sheet::new("Data")));
    for i in 0..1_500u32 {
        t.wb.sheet_mut(1).unwrap().cells.set(CellRef::new(4 * i, 0), Cell::formula(Formula::new(&format!("=SEQUENCE(3,1,{})", 10 * i))));
    }
    t.calc.recalc_all(&mut t.wb);
    assert_eq!(t.wb.sheet(1).unwrap().value(CellRef::new(4 * 700 + 2, 0)), Value::Number(7002.0));
    // 5000 cells pasted on the first sheet, one over the middle of the 701st array on the second.
    let mut changed: Vec<(usize, CellRef)> = (0..5_000u32).map(|i| (0, CellRef::new(i / 50, i % 50))).collect();
    changed.push((1, CellRef::new(4 * 700 + 1, 0)));
    for k in &changed {
        t.wb.sheet_mut(k.0).unwrap().cells.set(k.1, Cell::value(Value::Number(1.0)));
    }
    t.calc.cells_changed(&mut t.wb, &changed);
    let data = t.wb.sheet(1).unwrap();
    assert_eq!(data.value(CellRef::new(4 * 700, 0)), Value::Error(CellError::Spill));
    assert_eq!(data.value(CellRef::new(4 * 699 + 2, 0)), Value::Number(6992.0));
    assert_eq!(data.value(CellRef::new(4 * 701 + 2, 0)), Value::Number(7012.0));
}

/// `SUM`, `COUNT` and `AVERAGE` over blocks of constants share one pass-wide answer per block, and a
/// running total extends the shorter block's. Every result must equal the left-to-right sum of the
/// cells, bit for bit, with text, blanks, errors, formulas and a nonzero start in the mix.
#[test]
fn aggregates_over_ranges_match_a_plain_fold_bit_for_bit() {
    struct Rng(u64);
    impl Rng {
        fn next(&mut self, n: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0 % n
        }
    }
    let nums = [0.1, 0.2, 0.3, 1e16, -1e16, 1.0, 3.7, -0.0, 12345.678, 1e-9, 7.0];
    let rows = 40u32;
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut wb = Workbook::new();
    let fresh = |rng: &mut Rng, plain: bool| match rng.next(if plain { 8 } else { 14 }) {
        0 => Cell::value(Value::text("t")),
        1 => Cell::default(),
        2 => Cell::value(Value::Bool(true)),
        3 if !plain => Cell::value(Value::Error(CellError::NA)),
        4 if !plain => Cell::formula(Formula::new("=A1*2")),
        5 if !plain => Cell::formula(Formula::new("=\"x\"&B2")),
        _ => Cell::value(Value::Number(nums[rng.next(nums.len() as u64) as usize])),
    };
    // Columns A:C mostly numbers; E holds a formula column and some errors only in a few rows.
    for r in 0..rows {
        for col in 0..3 {
            let plain = !(r % 13 == 7 && col == 1);
            wb.sheet_mut(0).unwrap().cells.set(CellRef::new(r, col), fresh(&mut rng, plain));
        }
    }
    // Formulas in column H and up: (function, optional leading number, blocks).
    type Oracle<'a> = (CellRef, &'a str, Option<f64>, Vec<(u32, u32, u32, u32)>);
    let mut oracle: Vec<Oracle> = vec![];
    let funcs = ["SUM", "COUNT", "AVERAGE"];
    let mut at = 0;
    let mut add = |wb: &mut Workbook, f: &'static str, lead: Option<f64>, blocks: Vec<(u32, u32, u32, u32)>| {
        let args: Vec<String> = blocks
            .iter()
            .map(|&(r0, c0, r1, c1)| format!("{}{}:{}{}", (b'A' + c0 as u8) as char, r0 + 1, (b'A' + c1 as u8) as char, r1 + 1))
            .collect();
        let lead_s = lead.map(|l| format!("{l:e},")).unwrap_or_default();
        let cell = CellRef::new(at % rows, 7 + at / rows);
        wb.sheet_mut(0).unwrap().cells.set(cell, Cell::formula(Formula::new(&format!("={f}({lead_s}{})", args.join(",")))));
        oracle.push((cell, f, lead, blocks));
        at += 1;
    };
    // Running totals over a clean column and over a column with an error further down.
    for r in 0..rows {
        add(&mut wb, "SUM", None, vec![(0, 0, r, 0)]);
        add(&mut wb, "SUM", None, vec![(0, 1, r, 1)]);
        add(&mut wb, "COUNT", None, vec![(0, 0, r, 2)]);
    }
    for _ in 0..120 {
        let (r0, r1) = (rng.next(rows as u64) as u32, rng.next(rows as u64) as u32);
        let (c0, c1) = (rng.next(3) as u32, rng.next(3) as u32);
        let n = 1 + rng.next(2) as usize;
        let blocks = (0..n).map(|_| (r0.min(r1), c0.min(c1), r0.max(r1), c0.max(c1))).collect();
        let lead = [None, Some(1e16), Some(0.5), Some(2.0)][rng.next(4) as usize];
        let f = funcs[rng.next(3) as usize];
        add(&mut wb, f, lead, blocks);
    }
    let check = |wb: &Workbook, when: &str| {
        let sh = wb.sheet(0).unwrap();
        for (cell, f, lead, blocks) in &oracle {
            let (mut nums, mut count, mut error) = (Vec::new(), 0u64, None);
            if let Some(l) = *lead {
                nums.push(l);
                count += 1;
            }
            for &(r0, c0, r1, c1) in blocks {
                for r in r0..=r1 {
                    for col in c0..=c1 {
                        match sh.value(CellRef::new(r, col)) {
                            Value::Number(n) => {
                                nums.push(n);
                                count += 1;
                            }
                            Value::Error(e) if *f != "COUNT" => error = error.or(Some(e)),
                            _ => {}
                        }
                    }
                }
            }
            // SUM snaps only its last addition, matching Acc::finish. AVERAGE and the
            // running total use the unsapped left-to-right fold.
            let plain = nums.iter().fold(0.0, |a, n| a + n);
            let want = match (error, *f) {
                (Some(e), _) => Value::Error(e),
                (_, "SUM") => Value::number(gridcraft_core::arith::sum_snapped(&nums)),
                (_, "COUNT") => Value::number(count as f64),
                (_, _) if count == 0 => Value::Error(CellError::Div0),
                _ => Value::number(plain / count as f64),
            };
            let got = sh.value(*cell);
            let same = match (&got, &want) {
                (Value::Number(a), Value::Number(b)) => a.to_bits() == b.to_bits(),
                (a, b) => a == b,
            };
            assert!(same, "{when}: {:?} = {:?}, plain fold {:?}", cell, got, want);
        }
    };
    let mut calc = Calc::new();
    calc.rebuild(&wb);
    calc.recalc_all(&mut wb);
    check(&wb, "full recalc");
    for round in 0..30 {
        let mut changed = vec![];
        for _ in 0..1 + rng.next(4) {
            let at = CellRef::new(rng.next(rows as u64) as u32, rng.next(3) as u32);
            wb.sheet_mut(0).unwrap().cells.set(at, fresh(&mut rng, round % 2 == 0));
            changed.push((0, at));
        }
        calc.cells_changed(&mut wb, &changed);
        check(&wb, &format!("edit round {round}"));
    }
}

/// `rebuild` and `cells_changed` read formulas through `Formula::with_expr`, which borrows the
/// cached tree or parses on the fly. The dependency graph must come out the same for formulas that
/// carry their tree and for formulas that only carry their text (as after loading a file).
#[test]
fn graph_built_from_text_only_formulas_matches_cached() {
    fn run(cached: bool) -> Vec<Value> {
        let mut t = T::new();
        t.set("A1", "2");
        for (at, f) in [("B1", "=A1*10"), ("C1", "=B1+A1"), ("D1", "=SUM(A1:C1)"), ("E1", "=NOPE(")] {
            // E1 does not parse, so it has no tree either way and only covers the `None` branch.
            let mut formula = Formula::new(f);
            if !cached {
                formula.drop_cached_expr();
            }
            t.wb.sheet_mut(0).unwrap().cells.set(c(at), Cell::formula(formula));
        }
        t.calc.rebuild(&t.wb);
        t.calc.recalc_all(&mut t.wb);
        let mut out: Vec<Value> = ["B1", "C1", "D1", "E1"].iter().map(|a| t.get(a)).collect();
        // Editing the input must reach the dependents through the rebuilt graph.
        t.set("A1", "5");
        out.extend(["B1", "C1", "D1"].iter().map(|a| t.get(a)));
        // A text-only formula that is rewritten through `cells_changed` joins the graph too.
        let mut formula = Formula::new("=A1+100");
        if !cached {
            formula.drop_cached_expr();
        }
        t.wb.sheet_mut(0).unwrap().cells.set(c("F1"), Cell::formula(formula));
        t.calc.cells_changed(&mut t.wb, &[(0, c("F1"))]);
        t.set("A1", "7");
        out.push(t.get("F1"));
        out
    }
    let cached = run(true);
    assert_eq!(cached, run(false));
    assert_eq!(cached[4], Value::Number(50.0));
    assert_eq!(cached[7], Value::Number(107.0));
}

/// Makes `at` a Python cell showing `cached` (its value before this calculation), with `result`
/// as its kept result, and returns the cell's key for `Calc::cells_changed`.
fn plant_python(t: &mut T, at: &str, cached: Value, result: Value) -> (usize, CellRef) {
    use gridcraft_model::python::{PyCode, PyOutput};
    let output = PyOutput { value: result, type_name: "list".into(), preview: String::new(), convertible: true };
    let py = PyCode { output: Some(output), ..PyCode::new("[5, 6]") };
    let cell = Cell {
        value: cached,
        formula: None,
        style: gridcraft_model::StyleId::default(),
        rich: Default::default(),
        py: Some(std::sync::Arc::new(py)),
    };
    t.wb.sheet_mut(0).unwrap().cells.set(c(at), cell);
    (0, c(at))
}

fn column(values: &[f64]) -> Value {
    let data = values.iter().map(|v| Value::Number(*v)).collect();
    Value::Array(std::sync::Arc::new(gridcraft_core::Array::new(values.len(), 1, data).unwrap()))
}

#[test]
fn formulas_read_a_dirty_python_cell_after_it_is_laid_out() {
    // B1's result can't spill (B2 holds a value), so it is #SPILL!. A1, A2 and A3 come before
    // it in the pass; each must lay it out first rather than read its old value, 1.
    let build = |t: &mut T| {
        t.set("B2", "10");
        t.set("B3", "100");
        t.set("A1", "=B1");
        t.set("A2", "=MAX(B1:B3)");
        t.set("A3", "=SUM(B1:B3)");
        t.set("A4", "=COUNTA(B1:B3)");
        t.set("A5", "=SUMPRODUCT(--ISERROR(B1:B3))");
    };
    let check = |t: &T, how: &str| {
        assert_eq!(t.get("B1"), Value::Error(CellError::Spill), "{how}");
        assert_eq!(t.get("A1"), Value::Error(CellError::Spill), "{how}: a reference");
        assert_eq!(t.get("A2"), Value::Error(CellError::Spill), "{how}: a range read");
        assert_eq!(t.get("A3"), Value::Error(CellError::Spill), "{how}: a range walked cell by cell");
        assert_eq!(t.num("A4"), 3.0, "{how}");
        assert_eq!(t.num("A5"), 1.0, "{how}: the error is seen in the range");
    };

    // A full recalculation.
    let mut t = T::new();
    build(&mut t);
    plant_python(&mut t, "B1", Value::Number(1.0), column(&[5.0, 6.0]));
    t.calc.recalc_all(&mut t.wb);
    check(&t, "full");

    // An incremental one: B1 becomes a Python cell after its readers.
    let mut t = T::new();
    t.set("B1", "1");
    build(&mut t);
    assert_eq!((t.num("A1"), t.num("A3")), (1.0, 111.0));
    let k = plant_python(&mut t, "B1", Value::Number(1.0), column(&[5.0, 6.0]));
    t.calc.cells_changed(&mut t.wb, &[k]);
    check(&t, "incremental");

    // Unblocked, the readers see the new array.
    t.set("B2", "");
    assert_eq!((t.num("B1"), t.num("B2")), (5.0, 6.0));
    assert_eq!((t.num("A1"), t.num("A2"), t.num("A3")), (5.0, 100.0, 111.0));
}

#[test]
fn vlookup_hlookup_and_lookup_do_not_trigger_false_circular_refs_across_unused_columns() {
    use gridcraft_model::{Table, TableColumn};
    let mut t = T::new();
    // Minimal repro from the corpus audit:
    // B2:B3 look up column 3 (G) of E2:G4, while F2:F3 (column 2 of E2:G4) look up column 3 (C)
    // of A2:C4, and G2:G3 depend on F2:F3. Neither VLOOKUP ever reads column 2 of A2:C4 (B2:B4),
    // so there is no cycle.
    for (r, (k, c_val)) in [(2, ("k1", 100.0)), (3, ("k2", 200.0)), (4, ("k3", 300.0))] {
        t.set(&format!("A{r}"), k);
        t.set(&format!("C{r}"), &c_val.to_string());
        t.set(&format!("E{r}"), k);
        t.set(&format!("B{r}"), &format!("=VLOOKUP(A{r},$E$2:$G$4,3,FALSE)"));
        t.set(&format!("F{r}"), &format!("=VLOOKUP(E{r},$A$2:$C$4,3,FALSE)"));
        t.set(&format!("G{r}"), &format!("=F{r}*2"));
    }
    assert!(t.calc.circular.is_empty(), "false circular refs: {:?}", t.calc.circular);
    assert_eq!((t.num("B2"), t.num("B3"), t.num("B4")), (200.0, 400.0, 600.0));
    assert_eq!((t.num("F2"), t.num("F3"), t.num("F4")), (100.0, 200.0, 300.0));
    assert_eq!((t.num("G2"), t.num("G3"), t.num("G4")), (200.0, 400.0, 600.0));
    t.set("H2", "=VLOOKUP(\"k4\",$A$2:$C$4,3,)");
    assert_eq!(t.get("H2"), Value::Error(CellError::NA));

    // Same pattern inside a structured table `T[]` where column 2 (`calc1`) looks up column 4
    // (`calc2`) across `T[]`, and `T[]` itself spans `calc1`.
    let mut t2 = T::new();
    t2.wb.sheet_mut(0).unwrap().tables.push(Table {
        id: 1,
        name: "T".into(),
        xlsx_name: None,
        range: gridcraft_core::RangeRef::parse("A1:D3").unwrap(),
        header_row: true,
        totals_row: false,
        style: String::new(),
        columns: ["k", "calc1", "base", "calc2"]
            .into_iter()
            .map(|n| TableColumn {
                name: n.into(),
                totals: Default::default(),
                totals_label: None,
                formula: None,
                unique_name: None,
                query_field_id: None,
                xml: None,
            })
            .collect(),
        banded_rows: false,
        banded_cols: false,
        first_col: false,
        last_col: false,
        filter_button: false,
        filter: vec![],
        table_type: None,
        connection_id: None,
        query_table: None,
        uid: Default::default(),
    });
    for (c, h) in [("A1", "k"), ("B1", "calc1"), ("C1", "base"), ("D1", "calc2")] {
        t2.set(c, h);
    }
    t2.set("A2", "1");
    t2.set("C2", "15");
    t2.set("A3", "2");
    t2.set("C3", "25");
    t2.set("B2", "=VLOOKUP([@k],T[],4,FALSE)");
    t2.set("B3", "=VLOOKUP([@k],T[],4,FALSE)");
    t2.set("D2", "=[@base]*2");
    t2.set("D3", "=[@base]*2");
    assert!(t2.calc.circular.is_empty(), "false table circular refs: {:?}", t2.calc.circular);
    assert_eq!((t2.num("B2"), t2.num("B3"), t2.num("D2"), t2.num("D3")), (30.0, 50.0, 30.0, 50.0));

    // HLOOKUP and LOOKUP also avoid evaluating unused rows/columns of their lookup range.
    t2.set("F1", "10");
    t2.set("G1", "20");
    t2.set("F2", "=HLOOKUP(10,$F$1:$G$3,3,FALSE)");
    t2.set("G2", "=HLOOKUP(20,$F$1:$G$3,3,FALSE)");
    t2.set("F3", "100");
    t2.set("G3", "=LOOKUP(10,$F$1:$G$1,$F$3:$G$3)*3");
    assert!(t2.calc.circular.is_empty());
    assert_eq!((t2.num("F2"), t2.num("G2"), t2.num("G3")), (100.0, 300.0, 300.0));
}

#[test]
fn getpivotdata_reads_pivot_table_and_plain_cell_reports() {
    use gridcraft_model::{PivotField, PivotFilter, PivotFunc, PivotLayout, PivotTable, PivotValue};
    let mut t = T::new();
    // Rendered PivotTable on Sheet1:
    // Row 1: Region filter = "North"
    // Row 3: Column Labels (B3="Column Labels")
    // Row 4: A4="Row Labels", B4="Q1", C4="Q2", D4="Grand Total"
    // Row 5: A5="Bikes",      B5=120,  C5=180,  D5=300
    // Row 6: A6="Cars",       B6=50,   C6=70,   D6=120
    // Row 7: A7="Grand Total",B7=170,  C7=250,  D7=420
    t.set("A1", "Region");
    t.set("B1", "North");
    t.set("B3", "Column Labels");
    t.set("A4", "Row Labels");
    t.set("B4", "Q1");
    t.set("C4", "Q2");
    t.set("D4", "Grand Total");
    t.set("A5", "Bikes");
    t.set("B5", "120");
    t.set("C5", "180");
    t.set("D5", "300");
    t.set("A6", "Cars");
    t.set("B6", "50");
    t.set("C6", "70");
    t.set("D6", "120");
    t.set("A7", "Grand Total");
    t.set("B7", "170");
    t.set("C7", "250");
    t.set("D7", "420");
    t.wb.sheet_mut(0).unwrap().pivots.push(PivotTable {
        id: 1,
        name: "PivotTable1".into(),
        source: "Data!$A$1:$D$10".into(),
        anchor: CellRef::parse("A3").unwrap(),
        last_range: gridcraft_core::RangeRef::parse("A1:D7"),
        layout: PivotLayout::Compact,
        grand_totals_rows: true,
        grand_totals_cols: true,
        subtotals: true,
        subtotals_top: true,
        show_headers: true,
        rows: vec![PivotField { source_col: "Category".into(), ..Default::default() }],
        columns: vec![PivotField { source_col: "Quarter".into(), ..Default::default() }],
        values: vec![PivotValue { source_col: "Sales".into(), func: PivotFunc::Sum, name: "Sum of Sales".into(), ..Default::default() }],
        filters: vec![PivotFilter { source_col: "Region".into(), selected: Some(vec!["North".into()]), ..PivotFilter::default() }],
        ..Default::default()
    });

    t.set("F1", "=GETPIVOTDATA(\"Sales\",$A$3)");
    t.set("F2", "=GETPIVOTDATA(\"Sum of Sales\",$A$3,\"Category\",\"Bikes\")");
    t.set("F3", "=GETPIVOTDATA(\"Sales\",$A$3,\"Category\",\"Cars\",\"Quarter\",\"Q2\")");
    t.set("F4", "=GETPIVOTDATA(\"Sales\",$A$3,\"Quarter\",\"Q1\")");
    t.set("F5", "=GETPIVOTDATA(\"Sales\",$A$3,\"Region\",\"North\",\"Category\",\"Bikes\",\"Quarter\",\"Q1\")");
    t.set("F6", "=GETPIVOTDATA(\"Sales\",$A$3,\"Region\",\"South\")");
    t.set("F7", "=GETPIVOTDATA(\"Missing\",$A$3)");
    assert_eq!((t.num("F1"), t.num("F2"), t.num("F3"), t.num("F4"), t.num("F5")), (420.0, 300.0, 70.0, 170.0, 120.0));
    assert_eq!((t.get("F6"), t.get("F7")), (Value::Error(CellError::Ref), Value::Error(CellError::Ref)));

    // Plain-cell PivotTable fallback (when an external/DataModel cache was kept as plain cells).
    t.set("H1", "Department");
    t.set("I1", "Sum of Headcount");
    t.set("H2", "Engineering");
    t.set("I2", "85");
    t.set("H3", "Grand Total");
    t.set("I3", "140");
    t.set("J1", "=GETPIVOTDATA(\"Headcount\",$H$1)");
    t.set("J2", "=GETPIVOTDATA(\"Sum of Headcount\",$H$1,\"Department\",\"Engineering\")");
    t.set("J3", "=GETPIVOTDATA(\"Sum of Headcount\",$H$1,\"Bogus\",\"Engineering\")");
    t.set("J4", "=GETPIVOTDATA(\"Sum of Headcount\",$H$1,\"Department\",\"Missing\")");
    t.set("J5", "=GETPIVOTDATA(\"Headcount\",$XFD$1048576)");
    // 2D plain-cell PivotTable where the same item label ("North") appears on both axes.
    t.set("L1", "Sum of Revenue");
    t.set("M1", "Origin");
    t.set("L2", "Destination");
    t.set("M2", "North");
    t.set("N2", "South");
    t.set("O2", "Grand Total");
    t.set("L3", "North");
    t.set("M3", "10");
    t.set("N3", "25");
    t.set("O3", "35");
    t.set("L4", "Grand Total");
    t.set("M4", "10");
    t.set("N4", "25");
    t.set("O4", "35");
    t.set("P1", "=GETPIVOTDATA(\"Revenue\",$L$1,\"Destination\",\"North\",\"Origin\",\"South\")");
    // Unrelated third-column cell (T6) outside a 2-column report (R1:S5) must not bridge into R7:S7,
    // and a dependent formula in S3 reading an active GETPIVOTDATA cell (U1) must not record #CIRC!.
    t.set("R1", "Department");
    t.set("S1", "Sales");
    t.set("R2", "Engineering");
    t.set("S2", "85");
    t.set("S3", "=IF(U1>0,GETPIVOTDATA(\"Sales\",$R$1,\"Department\",\"Engineering\"),0)");
    t.set("R4", "Operations");
    t.set("S4", "55");
    t.set("R5", "Grand Total");
    t.set("S5", "140");
    t.set("T6", "Note outside report");
    t.set("R7", "Grand Total");
    t.set("S7", "999");
    t.set("U1", "=GETPIVOTDATA(\"Sales\",$R$1,\"Department\",\"Operations\")");
    t.set("U2", "=GETPIVOTDATA(\"Sales\",$R$1)");
    assert_eq!((t.num("U1"), t.num("U2"), t.num("S3")), (55.0, 140.0, 85.0));
    assert!(t.calc.circular.is_empty());
    assert_eq!((t.num("J1"), t.num("J2"), t.num("P1")), (140.0, 85.0, 25.0));
    assert_eq!((t.get("J3"), t.get("J4"), t.get("J5")), (Value::Error(CellError::Ref), Value::Error(CellError::Ref), Value::Error(CellError::Ref)));
}

#[test]
fn getpivotdata_covers_outline_tabular_compact_multi_values_subtotals_and_grand_total_flags() {
    use gridcraft_model::{PivotField, PivotFunc, PivotLayout, PivotTable, PivotValue};
    let mut t = T::new();
    // 1. Tabular layout with 2 row fields (Category, Sub), bottom subtotals, and 2 value fields on columns:
    // Row 1: A1="Category", B1="Sub", C1="Sum of Sales", D1="Count of Sales"
    // Row 2: A2="Bikes",    B2="Road", C2=100,           D2=2
    // Row 3: A3="",         B3="Mtn",  C3=150,           D3=3
    // Row 4: A4="Bikes Total", B4="",  C4=250,           D4=5
    // Row 5: A5="Grand Total", B5="",  C5=250,           D5=5
    for (cell, val) in [
        ("A1", "Category"),
        ("B1", "Sub"),
        ("C1", "Sum of Sales"),
        ("D1", "Count of Sales"),
        ("A2", "Bikes"),
        ("B2", "Road"),
        ("C2", "100"),
        ("D2", "2"),
        ("B3", "Mtn"),
        ("C3", "150"),
        ("D3", "3"),
        ("A4", "Bikes Total"),
        ("C4", "250"),
        ("D4", "5"),
        ("A5", "Grand Total"),
        ("C5", "250"),
        ("D5", "5"),
    ] {
        t.set(cell, val);
    }
    t.wb.sheet_mut(0).unwrap().pivots.push(PivotTable {
        id: 1,
        name: "TabularPT".into(),
        source: "Data!$A$1:$C$5".into(),
        anchor: CellRef::parse("A1").unwrap(),
        last_range: gridcraft_core::RangeRef::parse("A1:D5"),
        layout: PivotLayout::Tabular,
        grand_totals_rows: true,
        grand_totals_cols: true,
        subtotals: true,
        subtotals_top: false,
        show_headers: true,
        rows: vec![PivotField { source_col: "Category".into(), ..Default::default() }, PivotField { source_col: "Sub".into(), ..Default::default() }],
        columns: vec![],
        values: vec![
            PivotValue { source_col: "Sales".into(), func: PivotFunc::Sum, name: "Sum of Sales".into(), ..Default::default() },
            PivotValue { source_col: "Sales".into(), func: PivotFunc::Count, name: "Count of Sales".into(), ..Default::default() },
        ],
        ..Default::default()
    });
    t.set("F1", "=GETPIVOTDATA(\"Sum of Sales\",$A$1,\"Category\",\"Bikes\",\"Sub\",\"Mtn\")");
    t.set("F2", "=GETPIVOTDATA(\"Count of Sales\",$A$1,\"Category\",\"Bikes\",\"Sub\",\"Road\")");
    t.set("F3", "=GETPIVOTDATA(\"Sum of Sales\",$A$1,\"Category\",\"Bikes\")");
    t.set("F4", "=GETPIVOTDATA(\"Count of Sales\",$A$1)");
    t.set("F5", "=GETPIVOTDATA(\"Sum of Sales\",$A$1,\"Category\",\"Missing\")");
    assert_eq!((t.num("F1"), t.num("F2"), t.num("F3"), t.num("F4")), (150.0, 2.0, 250.0, 5.0));
    assert_eq!(t.get("F5"), Value::Error(CellError::Ref));

    // 2. Outline layout with top subtotals and grand_totals_cols = false:
    // Row 8:  A8="Category", B8="Sub", C8="Sum of Sales"
    // Row 9:  A9="Bikes",    B9="",    C9=250 (top subtotal on the outer item's header row)
    // Row 10: A10="",        B10="Road", C10=100
    for (cell, val) in [("A8", "Category"), ("B8", "Sub"), ("C8", "Sum of Sales"), ("A9", "Bikes"), ("C9", "250"), ("B10", "Road"), ("C10", "100")] {
        t.set(cell, val);
    }
    t.wb.sheet_mut(0).unwrap().pivots.push(PivotTable {
        id: 2,
        name: "OutlinePT".into(),
        source: "Data!$A$1:$C$5".into(),
        anchor: CellRef::parse("A8").unwrap(),
        last_range: gridcraft_core::RangeRef::parse("A8:C10"),
        layout: PivotLayout::Outline,
        grand_totals_rows: false,
        grand_totals_cols: false,
        subtotals: true,
        subtotals_top: true,
        show_headers: true,
        rows: vec![PivotField { source_col: "Category".into(), ..Default::default() }, PivotField { source_col: "Sub".into(), ..Default::default() }],
        columns: vec![],
        values: vec![PivotValue { source_col: "Sales".into(), func: PivotFunc::Sum, name: "Sum of Sales".into(), ..Default::default() }],
        ..Default::default()
    });
    t.set("G1", "=GETPIVOTDATA(\"Sum of Sales\",$A$8,\"Category\",\"Bikes\")");
    t.set("G2", "=GETPIVOTDATA(\"Sum of Sales\",$A$8,\"Category\",\"Bikes\",\"Sub\",\"Road\")");
    t.set("G3", "=GETPIVOTDATA(\"Sum of Sales\",$A$8)");
    assert_eq!((t.num("G1"), t.num("G2")), (250.0, 100.0));
    assert_eq!(t.get("G3"), Value::Error(CellError::Ref), "grand total disabled must return #REF!");

    // 3. Compact layout with values_on_rows = true:
    // Row 13: A13="Row Labels",     B13="Value"
    // Row 14: A14="Bikes",          B14=""
    // Row 15: A15="Sum of Sales",   B15=250
    // Row 16: A16="Count of Sales", B16=5
    // Row 17: A17="Total Sum of Sales", B17=250
    // Row 18: A18="Total Count of Sales", B18=5
    for (cell, val) in [
        ("A13", "Row Labels"),
        ("B13", "Value"),
        ("A14", "Bikes"),
        ("A15", "Sum of Sales"),
        ("B15", "250"),
        ("A16", "Count of Sales"),
        ("B16", "5"),
        ("A17", "Total Sum of Sales"),
        ("B17", "250"),
        ("A18", "Total Count of Sales"),
        ("B18", "5"),
    ] {
        t.set(cell, val);
    }
    t.wb.sheet_mut(0).unwrap().pivots.push(PivotTable {
        id: 3,
        name: "CompactValuesOnRowsPT".into(),
        source: "Data!$A$1:$C$5".into(),
        anchor: CellRef::parse("A13").unwrap(),
        last_range: gridcraft_core::RangeRef::parse("A13:B18"),
        layout: PivotLayout::Compact,
        grand_totals_rows: true,
        grand_totals_cols: true,
        subtotals: true,
        subtotals_top: true,
        show_headers: true,
        values_on_rows: true,
        rows: vec![PivotField { source_col: "Category".into(), ..Default::default() }],
        columns: vec![],
        values: vec![
            PivotValue { source_col: "Sales".into(), func: PivotFunc::Sum, name: "Sum of Sales".into(), ..Default::default() },
            PivotValue { source_col: "Sales".into(), func: PivotFunc::Count, name: "Count of Sales".into(), ..Default::default() },
        ],
        ..Default::default()
    });
    t.set("H1", "=GETPIVOTDATA(\"Sum of Sales\",$A$13,\"Category\",\"Bikes\")");
    t.set("H2", "=GETPIVOTDATA(\"Count of Sales\",$A$13,\"Category\",\"Bikes\")");
    t.set("H3", "=GETPIVOTDATA(\"Count of Sales\",$A$13)");
    assert_eq!((t.num("H1"), t.num("H2"), t.num("H3")), (250.0, 5.0, 5.0));
}

#[test]
fn full_column_match_and_sumifs_scale() {
    use gridcraft_model::{Cell, Formula, Sheet};
    let mut wb = Workbook::new();
    wb.sheets.clear();
    let mut data = Sheet::new("Data");
    let mut summary = Sheet::new("Summary");
    let mut report = Sheet::new("Report");
    let fcell = |f: String| Cell {
        value: Value::Empty,
        formula: Some(Formula::new(&f).into()),
        style: Default::default(),
        rich: Default::default(),
        py: None,
    };
    let vcell = |v: Value| Cell { value: v, formula: None, style: Default::default(), rich: Default::default(), py: None };
    for r in 12u32..2_500 {
        let row1 = r + 1;
        let asset_idx = (r - 12) / 31;
        let asset_name = Value::from(format!("Item-{asset_idx:04}"));
        data.set_cell(CellRef::new(r, 0), vcell(asset_name));
        data.set_cell(CellRef::new(r, 6), vcell(Value::Number(1.25)));
        data.set_cell(CellRef::new(r, 7), vcell(Value::Number(45.0)));

        report.set_cell(CellRef::new(r, 0), fcell(format!("Data!A{row1}")));
        report.set_cell(CellRef::new(r, 5), fcell(format!("IF(ROW(A{row1})=MATCH(A{row1},A:A,0),TRUE,FALSE)")));
        report.set_cell(CellRef::new(r, 6), fcell(format!("IFERROR(AVERAGE(H{row1}/Summary!$E$5,I{row1}/Summary!$E$6,J{row1}/Summary!$E$7),\"\")")));
        report.set_cell(CellRef::new(r, 7), fcell(format!("IF(F{row1},SUMIFS(K:K,N:N,A{row1}&\"_\"),\"NA\")")));
        report.set_cell(CellRef::new(r, 8), fcell(format!("IF(F{row1},SUMIFS(L:L,N:N,A{row1}&\"_\"),\"NA\")")));
        report.set_cell(CellRef::new(r, 9), fcell(format!("IF(F{row1},SUMIFS(M:M,N:N,A{row1}&\"_\"),\"NA\")")));
        report.set_cell(CellRef::new(r, 10), fcell(format!("Data!G{row1}")));
        report.set_cell(CellRef::new(r, 11), fcell(format!("Data!H{row1}")));
        report.set_cell(CellRef::new(r, 12), fcell(format!("IF(L{row1}>0,1,0)")));
        report.set_cell(CellRef::new(r, 13), fcell(format!("A{row1}&\"_\"")));
    }
    summary.set_cell(CellRef::new(4, 4), fcell("MAX(Report!H:H)".into()));
    summary.set_cell(CellRef::new(5, 4), fcell("MAX(Report!I:I)".into()));
    summary.set_cell(CellRef::new(6, 4), fcell("MAX(Report!J:J)".into()));
    wb.sheets.push(std::sync::Arc::new(data));
    wb.sheets.push(std::sync::Arc::new(summary));
    wb.sheets.push(std::sync::Arc::new(report));

    let mut calc = Calc::new();
    calc.recalc_all(&mut wb);

    let rep = wb.sheet(2).unwrap_or_else(|| panic!("Report"));
    assert_eq!(rep.value(CellRef::new(12, 5)), Value::Bool(true));
    assert_eq!(rep.value(CellRef::new(13, 5)), Value::Bool(false));
    assert_eq!(rep.value(CellRef::new(12, 7)), Value::Number(31.0 * 1.25));
    assert_eq!(rep.value(CellRef::new(12, 8)), Value::Number(31.0 * 45.0));
    assert_eq!(rep.value(CellRef::new(12, 9)), Value::Number(31.0));
    assert_eq!(rep.value(CellRef::new(13, 7)), Value::from("NA"));
}

#[test]
fn wide_table_vlookup_text_and_numeric_keys_and_unused_columns() {
    use gridcraft_model::{Cell, Formula, Sheet};
    let mut wb = Workbook::new();
    wb.sheets.clear();
    let mut data = Sheet::new("Data");
    let mut report = Sheet::new("Report");
    let fcell = |f: String| Cell {
        value: Value::Empty,
        formula: Some(Formula::new(&f).into()),
        style: Default::default(),
        rich: Default::default(),
        py: None,
    };
    let vcell = |v: Value| Cell { value: v, formula: None, style: Default::default(), rich: Default::default(), py: None };
    for r in 0u32..4_000 {
        let row1 = r + 1;
        // Column F (col 5): text key; Column G (col 6): value; Column H (col 7): numeric key; Column I (col 8): value.
        data.set_cell(CellRef::new(r, 5), vcell(Value::from(format!("Key-{r:04}"))));
        data.set_cell(CellRef::new(r, 6), vcell(Value::Number(f64::from(r) * 2.0)));
        data.set_cell(CellRef::new(r, 7), vcell(Value::Number(f64::from(r) + 10_000.0)));
        data.set_cell(CellRef::new(r, 8), vcell(Value::Number(f64::from(r) * 3.0)));
        // Column CV (col 99): formula that reads Report!B{row1} (would be a circular reference if VLOOKUP read unused columns).
        data.set_cell(CellRef::new(r, 99), fcell(format!("Report!B{row1}+1")));

        report.set_cell(CellRef::new(r, 0), vcell(Value::from(format!("Key-{r:04}"))));
        report.set_cell(CellRef::new(r, 1), fcell(format!("VLOOKUP(A{row1},Data!F:CV,2,0)")));
        report.set_cell(CellRef::new(r, 2), vcell(Value::Number(f64::from(r) + 10_000.0)));
        report.set_cell(CellRef::new(r, 3), fcell(format!("VLOOKUP(C{row1},Data!H:CV,2,0)")));
    }
    wb.sheets.push(std::sync::Arc::new(data));
    wb.sheets.push(std::sync::Arc::new(report));

    let mut calc = Calc::new();
    calc.recalc_all(&mut wb);

    let rep = wb.sheet(1).unwrap_or_else(|| panic!("Report"));
    assert_eq!(rep.value(CellRef::new(0, 1)), Value::Number(0.0));
    assert_eq!(rep.value(CellRef::new(3_999, 1)), Value::Number(3_999.0 * 2.0));
    assert_eq!(rep.value(CellRef::new(0, 3)), Value::Number(0.0));
    assert_eq!(rep.value(CellRef::new(3_999, 3)), Value::Number(3_999.0 * 3.0));
}

#[test]
fn aggregate_skip_errors_over_large_bounded_range_expression_trims_to_used_range() {
    let mut t = T::new();
    for (r, (k, v)) in [("K1", 10.0), ("K2", 20.0), ("K1", 35.0), ("K2", 50.0)].into_iter().enumerate() {
        let row1 = r + 2;
        t.set(&format!("A{row1}"), k);
        t.set(&format!("B{row1}"), &v.to_string());
    }
    t.set("C2", "=IFERROR(AGGREGATE(15,6,B3:$B$100000/(A3:$A$100000=A2),1),\"\")");
    t.set("C3", "=IFERROR(AGGREGATE(15,6,B4:$B$100000/(A4:$A$100000=A3),1),\"\")");
    t.set("C4", "=IFERROR(AGGREGATE(15,6,B5:$B$100000/(A5:$A$100000=A4),1),\"\")");
    assert_eq!(t.get("C2"), Value::Number(35.0));
    assert_eq!(t.get("C3"), Value::Number(50.0));
    assert_eq!(t.get("C4"), Value::from(""));
}

#[test]
fn aggregate_skip_errors_preserves_nested_countif_and_empty_matching_ranges() {
    let mut t = T::new();
    t.set("A1", "10");
    t.set("A2", "");
    t.set("B3", "7");
    t.set("C1", "=AGGREGATE(9,6,COUNTIF(A1:A100000,\"\"))");
    t.set("C2", "=AGGREGATE(15,6,B3:$B$20000/(A3:$A$20000=A2),1)");
    assert_eq!(t.get("C1"), Value::Number(99_999.0));
    assert_eq!(t.get("C2"), Value::Number(0.0));
}

#[test]
fn aggregate_filtered_div_sees_current_pass_spill_extent() {
    let mut t = T::new();
    t.set("A1", "=SEQUENCE(5)");
    t.set("B1", "=SEQUENCE(5,1,10,10)");
    t.set("C1", "=AGGREGATE(15,6,B1:$B$100000/(A1:$A$100000=4),1)");
    assert_eq!(t.get("C1"), Value::Number(40.0));
}

#[test]
fn vlookup_array_fallback_evaluates_table_expression_once() {
    let mut t = T::new();
    // With calc.rng seeded to 1, the first xorshift64* draw is < 0.5 and the second is >= 0.5.
    // Evaluating the table argument twice would pick the second branch instead of the first.
    t.set("A1", "=VLOOKUP(1,IF(RAND()<0.5,{1,10},{1,20}),2,0)");
    assert_eq!(t.get("A1"), Value::Number(10.0));
}

#[test]
fn disjoint_spills_do_not_scan_every_spill_owner() {
    // Many independent two-cell arrays: write-back must not walk all earlier owners for each one.
    let mut t = T::new();
    for i in 1..=2000 {
        t.wb.sheet_mut(0).unwrap().cells.set(c(&format!("A{}", i * 2 - 1)), Cell::formula(Formula::new("=SEQUENCE(2)")));
    }
    crate::recalc::OWNER_SCANS.with(|n| n.set(0));
    t.calc.recalc_all(&mut t.wb);
    assert_eq!((t.num("A2"), t.num("A4000")), (2.0, 2.0));
    let scans = crate::recalc::OWNER_SCANS.with(|n| n.get());
    assert!(scans < 10, "{scans} owner scans for 2000 disjoint spills");
}

#[test]
fn overlapping_spill_edit_sequences_match_a_full_recalc() {
    // Random short edit sequences on a small grid of arrays that run into each other (sizes from
    // shared cells, so one edit resizes several at once), with constants and clears in their way.
    // After every edit the incremental result must equal a full recalc of the same workbook.
    let seeds: u64 = std::env::var("GRIDCRAFT_SPILL_SEEDS").ok().and_then(|v| v.parse().ok()).unwrap_or(200);
    let steps: usize = std::env::var("GRIDCRAFT_SPILL_STEPS").ok().and_then(|v| v.parse().ok()).unwrap_or(20);
    let only: Option<u64> = std::env::var("GRIDCRAFT_SPILL_SEED").ok().and_then(|v| v.parse().ok());
    let next = |state: &mut u64| {
        *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = *state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };
    let seeds: Vec<u64> = match only {
        Some(s) => vec![s],
        None => (0..seeds).collect(),
    };
    for seed in seeds {
        let mut state = seed;
        let mut t = T::new();
        // Sizes in J1:J4.
        for (i, n) in [2, 3, 1, 4].iter().enumerate() {
            t.set(&format!("J{}", i + 1), &n.to_string());
        }
        let mut log: Vec<(String, String)> = Vec::new();
        for step in 0..steps {
            let r = next(&mut state);
            let at = format!("{}{}", (b'A' + (r % 6) as u8) as char, 1 + (r >> 8) % 6);
            let kind = (r >> 16) % 14;
            let (at, input) = match kind {
                0..=3 => {
                    let a = 1 + (r >> 24) % 4;
                    let b = 1 + (r >> 28) % 4;
                    (at, format!("=SEQUENCE($J${a},$J${b})"))
                }
                4 => (at, format!("=SEQUENCE({},{})", 1 + (r >> 24) % 3, 1 + (r >> 28) % 3)),
                5 => (format!("J{}", 1 + (r >> 24) % 4), (1 + (r >> 28) % 4).to_string()),
                6 => (at, "x".to_string()),
                7 | 8 => (at, String::new()),
                9 => (format!("K{}", 1 + (r >> 24) % 6), "=SUM(A1:F6)".to_string()),
                10 => {
                    // An earlier edit again (often putting back what a cell held before, as undo does).
                    match log.len() {
                        0 => (at, String::new()),
                        n => log[(r >> 24) as usize % n].clone(),
                    }
                }
                11 => (format!("{}{}", (b'A' + ((r >> 24) % 6) as u8) as char, 1 + (r >> 32) % 6), (1 + (r >> 40) % 3).to_string()),
                // Several cells in one edit (a fill, or clearing a range): a 2x2 block from `at`.
                12 => (format!("{at}+"), String::new()),
                _ => (format!("{at}+"), format!("=SEQUENCE($J${},$J${})", 1 + (r >> 24) % 4, 1 + (r >> 28) % 4)),
            };
            log.push((at.clone(), input.clone()));
            if let Some(from) = at.strip_suffix('+') {
                let from = c(from);
                let keys: Vec<(usize, CellRef)> =
                    (0..2).flat_map(|dr| (0..2).map(move |dc| (0, CellRef { row: from.row + dr, col: from.col + dc }))).collect();
                for k in &keys {
                    let cell = if input.is_empty() { Cell::value(Value::Empty) } else { Cell::formula(Formula::new(&input)) };
                    t.wb.sheet_mut(0).unwrap().cells.set(k.1, cell);
                }
                t.calc.cells_changed(&mut t.wb, &keys);
            } else {
                t.set(&at, &input);
            }
            let mut fresh = t.wb.clone();
            Calc::new().recalc_all(&mut fresh);
            let (a, b) = (t.wb.sheet(0).unwrap(), fresh.sheet(0).unwrap());
            for row in 0..12 {
                for col in 0..12 {
                    let cell = CellRef { row, col };
                    assert_eq!(a.value(cell), b.value(cell), "seed {seed} step {step}: {cell} incremental vs full recalc after {log:?}");
                }
            }
            let mut ka: Vec<_> = a.spill_ranges.iter().map(|(k, v)| (*k, *v)).collect();
            let mut kb: Vec<_> = b.spill_ranges.iter().map(|(k, v)| (*k, *v)).collect();
            ka.sort_by_key(|(k, _)| (k.row, k.col));
            kb.sort_by_key(|(k, _)| (k.row, k.col));
            assert_eq!(ka, kb, "seed {seed} step {step}: spill layout after {log:?}");
        }
    }
}

/// An Excel 2013 cache is read again with SUMPRODUCT taking a reference to one cell as the value
/// in it (`OneCellReading::Scalar`), so text there is `#VALUE!`; every other evaluation reads it
/// as an array, as above. A workbook saved by Excel 15.0300 caches `#VALUE!`
/// for the shape of `nested` below, where Excel 16.114 calculates `#DIV/0!`: SUMPRODUCT is 0 over
/// the empty text, the divisor `SQRT(0)` is 0, and the error of a division's left operand comes
/// before its division by zero (`=NA()/0` is `#N/A`, `=("a"+1)/SQRT(SUM(Z20)*SUM(Z20))` `#VALUE!`).
#[test]
fn sumproduct_reads_a_one_cell_reference_as_its_value_for_an_excel_2013_cache() {
    use crate::eval::OneCellReading::{Array, Scalar};
    let mut t = T::new();
    t.set("A1", "=IF(FALSE,1,\"\")");
    t.set("A2", "=\"4\"");
    t.set("B1", "2");
    t.set("B2", "3");
    let eval = |formula: &str, reading| {
        let e = gridcraft_formula::parse(formula).unwrap();
        crate::recalc::evaluate_expr_as(&t.wb, 0, c("D1"), &e, reading)
    };
    let (value, zero) = (Value::Error(CellError::Value), Value::Number(0.0));
    // A reference to one cell, however it is written, over text.
    for f in [
        "SUMPRODUCT(A1,B1)",
        "SUMPRODUCT(A1:A1,B1:B1)",
        "SUMPRODUCT(A2,B1)",
        "SUMPRODUCT(B1,A2:A2)",
        "SUMPRODUCT(INDEX(A1:A2,2),B1)",
        "SUMPRODUCT(OFFSET(A1,0,0),B1)",
        "SUMPRODUCT(INDEX(A1:A2,1):INDEX(A1:A2,1),INDEX(B1:B2,1):INDEX(B1:B2,1))",
    ] {
        assert_eq!(eval(f, Scalar), value, "{f}");
        assert_eq!(eval(f, Array), zero, "{f}");
    }
    // Numbers, and arrays of more than one cell, are read the same way.
    for (f, want) in [
        ("SUMPRODUCT(B1,B1)", 4.0),
        ("SUMPRODUCT(B1:B1,B1)", 4.0),
        ("SUMPRODUCT(INDEX(B1:B2,1):INDEX(B1:B2,1),B1)", 4.0),
        ("SUMPRODUCT(A1:A2,B1:B2)", 0.0),
        ("SUMPRODUCT(B1:B2,B1:B2)", 13.0),
    ] {
        for reading in [Array, Scalar] {
            assert_eq!(eval(f, reading), Value::Number(want), "{f}");
        }
    }
    // Nested in a division, as in that workbook.
    let (text, number) = ("INDEX(A1:A2,1):INDEX(A1:A2,1)", "INDEX(B1:B2,1):INDEX(B1:B2,1)");
    let nested = format!("IF(TRUE,SUMPRODUCT({text},{number})/SQRT(SUM({text})*SUM(A1)),\"\")");
    assert_eq!(eval(&nested, Array), Value::Error(CellError::Div0));
    assert_eq!(eval(&nested, Scalar), value);
    // Calculating a cell reads it as an array.
    t.set("D1", &format!("={nested}"));
    assert_eq!(t.get("D1"), Value::Error(CellError::Div0));
}
/// A computed criterion whose formula runs a database function over the same criteria counts as
/// not met inside itself: before, each record's check ran the function again for every record, at
/// every level, so the work grew exponentially with the nesting allowed.
#[test]
fn computed_criterion_that_reenters_itself_is_not_met() {
    let mut t = T::new();
    for (r, (name, age)) in [("name", "age"), ("a", "1"), ("b", "2"), ("c", "3"), ("d", "4"), ("e", "5")].iter().enumerate() {
        t.set(&format!("F{}", r + 2), name);
        t.set(&format!("G{}", r + 2), age);
    }
    t.set("N46", "Formula");
    t.set("N47", "=DCOUNT($F$2:$G$7,\"age\",$N$46:$N$47)>0");
    t.set("B60", "=DCOUNT($F$2:$G$7,\"age\",N46:N47)");
    assert_eq!(t.num("B60"), 0.0);
}

/// A criteria range that computes an error (INDIRECT of text that names no range) is that error:
/// the *IF(S) functions take a reference there, so Excel doesn't count the error as a cell.
#[test]
fn criteria_range_given_an_error_is_that_error() {
    let mut t = T::new();
    t.set("A1", "TableName[ColumnName]");
    t.set("B1", "=COUNTIF(INDIRECT(A1),\">= \"&MIN(INDIRECT(A1)))");
    t.set("B2", "=SUMIF(INDIRECT(A1),1)");
    t.set("B3", "=COUNTIFS(A1:A2,\"x\",INDIRECT(A1),1)");
    t.set("B4", "=SUMIFS(A1:A2,INDIRECT(A1),1)");
    t.set("B5", "=COUNTIF(INDIRECT(\"A1\"),\"T*\")");
    for at in ["B1", "B2", "B3", "B4"] {
        assert_eq!(t.get(at), Value::Error(CellError::Ref), "{at}");
    }
    assert_eq!(t.num("B5"), 1.0);
}

/// A whole-column or whole-row criteria range covers every cell of it, blanks past the used range
/// included: Excel 365 gives `COUNTIF($G:$G,"<>23")` = 1048575 over a column holding one 23, and
/// `COUNTIF($Y:$Y,"")` counts the empty cells of the whole column.
#[test]
fn whole_column_criteria_ranges_count_the_blanks_past_the_used_range() {
    let mut t = T::new();
    t.set("A1", "23");
    t.set("A2", "x");
    t.set("B1", "1");
    t.set("C5", "q");
    t.set("D1", "=COUNTIF(A:A,\"<>23\")");
    t.set("D2", "=COUNTIF(A:A,\"\")");
    t.set("D3", "=COUNTIFS(A:A,\"<>x\",B:B,\"\")");
    t.set("D4", "=COUNTBLANK(A:A)");
    t.set("D5", "=COUNTIF(A:A,\">0\")");
    t.set("D6", "=SUMIFS(B:B,A:A,\"<>x\")");
    t.set("D7", "=COUNTIF(5:5,\"<>q\")");
    assert_eq!(t.num("D1"), 1_048_575.0);
    assert_eq!(t.num("D2"), 1_048_574.0);
    assert_eq!(t.num("D3"), 1_048_574.0);
    assert_eq!(t.num("D4"), 1_048_574.0);
    assert_eq!(t.num("D5"), 1.0);
    assert_eq!(t.num("D6"), 1.0);
    assert_eq!(t.num("D7"), 16_383.0);
}

#[test]
fn single_criterion_aggregates_match_blanks_past_the_used_range() {
    let mut t = T::new();
    let mut data = gridcraft_model::Sheet::new("Data");
    data.set_value(c("B1"), Value::Number(99.0));
    data.set_value(c("B8"), Value::Number(4.0));
    data.set_value(c("B10"), Value::Number(12.0));
    t.wb.sheets.push(std::sync::Arc::new(data));
    t.calc.rebuild(&t.wb);
    t.set("A1", "occupied");
    t.set("C1", "=SUMIF(A:A,\"\",Data!B1)");
    t.set("C2", "=AVERAGEIF(A:A,\"\",Data!B1)");
    assert_eq!(t.get("C1"), Value::Number(16.0));
    assert_eq!(t.get("C2"), Value::Number(8.0));
}

#[test]
fn getpivotdata_matches_blank_items_and_numeric_tolerance_and_captions() {
    use gridcraft_model::{PivotDataCell, PivotField, PivotFunc, PivotItemRef, PivotTable, PivotValue};
    let mut t = T::new();
    // Synthetic rendered PivotTable at A3:C6 with an empty intersection cell (B5) and a (blank) row item (A6).
    t.set("A3", "Row Labels");
    t.set("B3", "1");
    t.set("C3", "Grand Total");
    t.set("A4", "Alpha");
    t.set("B4", "42");
    t.set("C4", "42");
    t.set("A5", "Beta");
    t.set("C5", "10");
    t.set("A6", "(blank)");
    t.set("B6", "7");
    t.set("C6", "7");
    let pt = PivotTable {
        id: 1,
        name: "Pivot1".into(),
        anchor: CellRef::parse("A3").unwrap(),
        last_range: gridcraft_core::RangeRef::parse("A3:C6"),
        rows: vec![PivotField { source_col: "Group".into(), caption: Some("DisplayGroup".into()), ..Default::default() }],
        columns: vec![PivotField { source_col: "Bin".into(), ..Default::default() }],
        values: vec![PivotValue { source_col: "Amt".into(), func: PivotFunc::Sum, name: "Sum of Amt".into(), ..Default::default() }],
        ..Default::default()
    };
    let it = |f: &str, l: &str, v: Value| PivotItemRef { field: f.into(), label: l.into(), value: v };
    pt.data_index.set_cells(vec![
        PivotDataCell {
            data_field: "Sum of Amt".into(),
            source_col: "Amt".into(),
            items: vec![it("Group", "Alpha", Value::text("Alpha")), it("Bin", "1", Value::Number(1.0 + 1e-13))],
            row: 1,
            col: 1,
        },
        PivotDataCell {
            data_field: "Sum of Amt".into(),
            source_col: "Amt".into(),
            items: vec![it("Group", "Beta", Value::text("Beta")), it("Bin", "1", Value::Number(1.0))],
            row: 2,
            col: 1,
        },
        PivotDataCell {
            data_field: "Sum of Amt".into(),
            source_col: "Amt".into(),
            items: vec![it("Group", "(blank)", Value::Empty), it("Bin", "1", Value::Number(1.0))],
            row: 3,
            col: 1,
        },
        PivotDataCell {
            data_field: "Sum of Amt".into(),
            source_col: "Amt".into(),
            items: vec![it("Group", "Zero", Value::text("Zero")), it("Bin", "0", Value::Number(0.0))],
            row: 1,
            col: 2,
        },
    ]);
    t.wb.sheet_mut(0).unwrap().pivots.push(pt);

    // Omitted item arg `,,` and `""` both match the `(blank)` item.
    t.set("E1", r#"=GETPIVOTDATA("Sum of Amt",$A$3,"Group",,"Bin",1)"#);
    t.set("E2", r#"=GETPIVOTDATA("Sum of Amt",$A$3,"Group","","Bin",1)"#);
    // 1e-12 relative numeric tolerance matches `1` against `1 + 1e-13`, and field caption matches `Group`.
    t.set("E3", r#"=GETPIVOTDATA("Amt",$A$3,"DisplayGroup","Alpha","Bin",1)"#);
    // Empty intersection cell in the report returns Empty (coercing to 0 in `<>0`), not `#REF!`.
    t.set("E4", r#"=IF(GETPIVOTDATA("Amt",$A$3,"Group","Beta","Bin",1)<>0,1,0)"#);
    // Pure relative tolerance (no 1.0 absolute floor): `0` matches `0`, NOT `1e-13`.
    t.set("E5", r#"=GETPIVOTDATA("Amt",$A$3,"Group","Zero","Bin",0)"#);
    t.set("E6", r#"=GETPIVOTDATA("Amt",$A$3,"Group","Zero","Bin",1E-13)"#);
    assert_eq!((t.num("E1"), t.num("E2"), t.num("E3"), t.num("E4"), t.num("E5")), (7.0, 7.0, 42.0, 0.0, 42.0));
    assert_eq!(t.get("E6"), Value::Error(CellError::Ref));
}

#[test]
fn getpivotdata_prefers_exact_numeric_over_tolerance_and_label_hit() {
    use gridcraft_model::{PivotDataCell, PivotField, PivotFunc, PivotItemRef, PivotTable, PivotValue};
    let mut t = T::new();
    t.set("A3", "Row Labels");
    t.set("B3", "1");
    t.set("A4", "Near-near");
    t.set("B4", "10");
    t.set("A5", "Near-exact");
    t.set("B5", "20");
    t.set("A6", "Label-0.6");
    t.set("B6", "5");
    t.set("A7", "Label-tol");
    t.set("B7", "30");
    t.set("A8", "LabelOnly");
    t.set("B8", "50");
    let pt = PivotTable {
        id: 1,
        name: "Pivot1".into(),
        anchor: CellRef::parse("A3").unwrap(),
        last_range: gridcraft_core::RangeRef::parse("A3:B8"),
        rows: vec![PivotField { source_col: "Group".into(), ..Default::default() }],
        columns: vec![PivotField { source_col: "Bin".into(), ..Default::default() }],
        values: vec![PivotValue { source_col: "Amt".into(), func: PivotFunc::Sum, name: "Sum of Amt".into(), ..Default::default() }],
        ..Default::default()
    };
    let it = |f: &str, l: &str, v: Value| PivotItemRef { field: f.into(), label: l.into(), value: v };
    let cell = |group: &str, val: f64, row: u32| PivotDataCell {
        data_field: "Sum of Amt".into(),
        source_col: "Amt".into(),
        items: vec![it("Group", group, Value::text(group)), it("Bin", "1", Value::Number(val))],
        row,
        col: 1,
    };
    pt.data_index.set_cells(vec![
        // `0.9999999999995` precedes `1.0` and both display as `"1"`.
        cell("Near", 0.999_999_999_999_5, 1),
        cell("Near", 1.0, 2),
        // `0.6` (label hit `"1"`) precedes `1.0 + 1e-13` (tolerance hit).
        cell("Label", 0.6, 3),
        cell("Label", 1.0 + 1e-13, 4),
        // Only a formatted-label hit exists.
        cell("LabelOnly", 0.6, 5),
    ]);
    t.wb.sheet_mut(0).unwrap().pivots.push(pt);

    // Exact `1` must hit `1.0` (20), not the preceding near-equal `0.9999999999995` (10).
    t.set("E1", r#"=GETPIVOTDATA("Amt",$A$3,"Group","Near","Bin",1)"#);
    // Exact `0.9999999999995` still hits its own item (10).
    t.set("E2", r#"=GETPIVOTDATA("Amt",$A$3,"Group","Near","Bin",0.9999999999995)"#);
    // No exact item: `1 + 6e-13` is within 1e-12 of `1.0` (not `0.9999999999995`) -> 20.
    t.set("E3", r#"=GETPIVOTDATA("Amt",$A$3,"Group","Near","Bin",1+6E-13)"#);
    // No exact item: `1 + 1e-13` matches via tolerance, preferring the nearest item (`1.0`, 20)
    // over the earlier but farther tolerant item (`0.9999999999995`, 10).
    t.set("E4", r#"=GETPIVOTDATA("Amt",$A$3,"Group","Near","Bin",1+1E-13)"#);
    // No exact item: tolerance match (`1 + 1e-13`, 30) beats formatted-label hash hit (`0.6`, 5).
    t.set("E5", r#"=GETPIVOTDATA("Amt",$A$3,"Group","Label","Bin",1)"#);
    // Neither exact nor tolerant: falls back to formatted-label hit (`0.6`, 50).
    t.set("E6", r#"=GETPIVOTDATA("Amt",$A$3,"Group","LabelOnly","Bin",1)"#);
    assert_eq!((t.num("E1"), t.num("E2"), t.num("E3"), t.num("E4"), t.num("E5"), t.num("E6")), (20.0, 10.0, 20.0, 20.0, 30.0, 50.0));
}

#[test]
fn getpivotdata_keeps_blank_queries_separate_from_literal_blank_item() {
    use gridcraft_model::{PivotDataCell, PivotField, PivotFunc, PivotItemRef, PivotTable, PivotValue};
    let make = |items: Vec<(Value, &str)>| {
        let mut t = T::new();
        t.set("A3", "Row Labels");
        t.set("B3", "Sum of Amt");
        let mut cells = Vec::new();
        for (idx, (val, total)) in items.iter().enumerate() {
            let r = idx as u32 + 1;
            t.set(&format!("A{}", 3 + r), "(blank)");
            t.set(&format!("B{}", 3 + r), total);
            cells.push(PivotDataCell {
                data_field: "Sum of Amt".into(),
                source_col: "Amt".into(),
                items: vec![PivotItemRef { field: "Group".into(), label: "(blank)".into(), value: val.clone() }],
                row: r,
                col: 1,
            });
        }
        let pt = PivotTable {
            id: 1,
            name: "Pivot1".into(),
            anchor: CellRef::parse("A3").unwrap(),
            last_range: gridcraft_core::RangeRef::parse(&format!("A3:B{}", 3 + items.len())),
            rows: vec![PivotField { source_col: "Group".into(), ..Default::default() }],
            values: vec![PivotValue { source_col: "Amt".into(), func: PivotFunc::Sum, name: "Sum of Amt".into(), ..Default::default() }],
            ..Default::default()
        };
        pt.data_index.set_cells(cells);
        t.wb.sheet_mut(0).unwrap().pivots.push(pt);
        t.set("E1", r#"=GETPIVOTDATA("Amt",$A$3,"Group","")"#);
        t.set("E2", r#"=GETPIVOTDATA("Amt",$A$3,"Group",)"#);
        t.set("E3", r#"=GETPIVOTDATA("Amt",$A$3,"Group",Z1)"#);
        t.set("E4", r#"=GETPIVOTDATA("Amt",$A$3,"Group","(blank)")"#);
        t
    };

    // Literal `"(blank)"` precedes genuinely empty item: blank queries hit empty (7), literal hits literal (100).
    let lit_first = make(vec![(Value::text("(blank)"), "100"), (Value::Empty, "7")]);
    assert_eq!((lit_first.num("E1"), lit_first.num("E2"), lit_first.num("E3"), lit_first.num("E4")), (7.0, 7.0, 7.0, 100.0));

    // Genuinely empty item precedes literal `"(blank)"`: still kept separate.
    let empty_first = make(vec![(Value::Empty, "7"), (Value::text("(blank)"), "100")]);
    assert_eq!((empty_first.num("E1"), empty_first.num("E2"), empty_first.num("E3"), empty_first.num("E4")), (7.0, 7.0, 7.0, 100.0));

    // Only literal `"(blank)"` exists: blank queries must NOT match it (`#REF!`), literal matches (100).
    let lit_only = make(vec![(Value::text("(blank)"), "100")]);
    assert_eq!(lit_only.get("E1"), Value::Error(CellError::Ref));
    assert_eq!(lit_only.get("E2"), Value::Error(CellError::Ref));
    assert_eq!(lit_only.get("E3"), Value::Error(CellError::Ref));
    assert_eq!(lit_only.num("E4"), 100.0);

    // Only genuinely empty item exists: blank queries match it, and literal `"(blank)"` falls back to it.
    let empty_only = make(vec![(Value::Empty, "7")]);
    assert_eq!((empty_only.num("E1"), empty_only.num("E2"), empty_only.num("E3"), empty_only.num("E4")), (7.0, 7.0, 7.0, 7.0));
}

#[test]
fn getpivotdata_per_pair_scoring_mixed_pairs_and_blank_plus_bin() {
    use gridcraft_model::{PivotDataCell, PivotField, PivotFunc, PivotItemRef, PivotTable, PivotValue};
    let it = |f: &str, l: &str, v: Value| PivotItemRef { field: f.into(), label: l.into(), value: v };

    // 1. Mixed numeric pairs: fields `A` and `B` both formatted `"0"`.
    //    Row 1: `(A=0.6, B=0.6) -> 5` (2 fallbacks); Row 2: `(A=1.0, B=0.6) -> 20` (1 exact + 1 fallback).
    //    Query `(A=1, B=1)` must pick Row 2 (`20`), not Row 1 (`5`).
    let mut t = T::new();
    t.set("A3", "A");
    t.set("B3", "1");
    t.set("A4", "1");
    t.set("B4", "5");
    t.set("A5", "1");
    t.set("B5", "20");
    let pt = PivotTable {
        id: 1,
        name: "Pivot1".into(),
        anchor: CellRef::parse("A3").unwrap(),
        last_range: gridcraft_core::RangeRef::parse("A3:B5"),
        rows: vec![PivotField { source_col: "A".into(), ..Default::default() }],
        columns: vec![PivotField { source_col: "B".into(), ..Default::default() }],
        values: vec![PivotValue { source_col: "Sales".into(), func: PivotFunc::Sum, name: "Sum of Sales".into(), ..Default::default() }],
        ..Default::default()
    };
    pt.data_index.set_cells(vec![
        PivotDataCell {
            data_field: "Sum of Sales".into(),
            source_col: "Sales".into(),
            items: vec![it("A", "1", Value::Number(0.6)), it("B", "1", Value::Number(0.6))],
            row: 1,
            col: 1,
        },
        PivotDataCell {
            data_field: "Sum of Sales".into(),
            source_col: "Sales".into(),
            items: vec![it("A", "1", Value::Number(1.0)), it("B", "1", Value::Number(0.6))],
            row: 2,
            col: 1,
        },
    ]);
    t.wb.sheet_mut(0).unwrap().pivots.push(pt);
    t.set("E1", r#"=GETPIVOTDATA("Sales",$A$3,"A",1,"B",1)"#);
    assert_eq!(t.num("E1"), 20.0);

    // 2. Empty-first Group + literal `"(blank)"` item + Bin label fallback (`0.6` formatted `"1"`):
    //    querying `Group="(blank)"` + `Bin=1` must hit the literal `"(blank)"` cell (1 exact + 1 fallback),
    //    not the preceding Empty cell (2 fallbacks), while blank `Group=""` + `Bin=1` hits the Empty cell.
    let mut t2 = T::new();
    t2.set("A3", "Group");
    t2.set("B3", "1");
    t2.set("A4", "(blank)");
    t2.set("B4", "7");
    t2.set("A5", "(blank)");
    t2.set("B5", "100");
    let pt2 = PivotTable {
        id: 1,
        name: "Pivot1".into(),
        anchor: CellRef::parse("A3").unwrap(),
        last_range: gridcraft_core::RangeRef::parse("A3:B5"),
        rows: vec![PivotField { source_col: "Group".into(), ..Default::default() }],
        columns: vec![PivotField { source_col: "Bin".into(), ..Default::default() }],
        values: vec![PivotValue { source_col: "Sales".into(), func: PivotFunc::Sum, name: "Sum of Sales".into(), ..Default::default() }],
        ..Default::default()
    };
    pt2.data_index.set_cells(vec![
        PivotDataCell {
            data_field: "Sum of Sales".into(),
            source_col: "Sales".into(),
            items: vec![it("Group", "(blank)", Value::Empty), it("Bin", "1", Value::Number(0.6))],
            row: 1,
            col: 1,
        },
        PivotDataCell {
            data_field: "Sum of Sales".into(),
            source_col: "Sales".into(),
            items: vec![it("Group", "(blank)", Value::text("(blank)")), it("Bin", "1", Value::Number(0.6))],
            row: 2,
            col: 1,
        },
    ]);
    t2.wb.sheet_mut(0).unwrap().pivots.push(pt2);
    t2.set("E1", r#"=GETPIVOTDATA("Sales",$A$3,"Group","(blank)","Bin",1)"#);
    t2.set("E2", r#"=GETPIVOTDATA("Sales",$A$3,"Group","","Bin",1)"#);
    t2.set("E3", r#"=GETPIVOTDATA("Sales",$A$3,"Group",,"Bin",1)"#);
    assert_eq!((t2.num("E1"), t2.num("E2"), t2.num("E3")), (100.0, 7.0, 7.0));
}

#[test]
fn getpivotdata_rejects_duplicate_canonical_and_caption_alias() {
    use gridcraft_model::{PivotDataCell, PivotField, PivotFunc, PivotItemRef, PivotTable, PivotValue};
    let mut t = T::new();
    t.set("A3", "Area");
    t.set("B3", "Widget");
    t.set("A4", "East");
    t.set("B4", "42");
    let pt = PivotTable {
        id: 1,
        name: "Pivot1".into(),
        anchor: CellRef::parse("A3").unwrap(),
        last_range: gridcraft_core::RangeRef::parse("A3:B4"),
        rows: vec![PivotField { source_col: "Region".into(), caption: Some("Area".into()), ..Default::default() }],
        columns: vec![PivotField { source_col: "Product".into(), ..Default::default() }],
        values: vec![PivotValue { source_col: "Sales".into(), func: PivotFunc::Sum, name: "Sum of Sales".into(), ..Default::default() }],
        ..Default::default()
    };
    let it = |f: &str, l: &str, v: Value| PivotItemRef { field: f.into(), label: l.into(), value: v };
    pt.data_index.set_cells(vec![PivotDataCell {
        data_field: "Sum of Sales".into(),
        source_col: "Sales".into(),
        items: vec![it("Region", "East", Value::text("East")), it("Product", "Widget", Value::text("Widget"))],
        row: 1,
        col: 1,
    }]);
    t.wb.sheet_mut(0).unwrap().pivots.push(pt);
    // Valid single-reference queries by canonical name or custom caption still work.
    t.set("E1", r#"=GETPIVOTDATA("Sales",$A$3,"Region","East","Product","Widget")"#);
    t.set("E2", r#"=GETPIVOTDATA("Sales",$A$3,"Area","East","Product","Widget")"#);
    // Naming the same field via canonical name AND custom caption must return #REF! (not match Region twice).
    t.set("E3", r#"=GETPIVOTDATA("Sales",$A$3,"Region","East","Area","East")"#);
    t.set("E4", r#"=GETPIVOTDATA("Sales",$A$3,"Area","East","Region","East")"#);
    assert_eq!((t.num("E1"), t.num("E2")), (42.0, 42.0));
    assert_eq!(t.get("E3"), Value::Error(CellError::Ref));
    assert_eq!(t.get("E4"), Value::Error(CellError::Ref));
}

#[test]
fn criteria_range_error_propagates_through_ifs_functions() {
    let mut t = T::new();
    for (r, (k, v)) in [("a", "10"), ("a", "20"), ("b", "30")].iter().enumerate() {
        t.set(&format!("A{}", r + 1), k);
        t.set(&format!("B{}", r + 1), v);
    }
    t.set("D1", "missing");
    t.set("E1", r#"=AVERAGEIFS(B1:B3,A1:A3,"a",OFFSET(B1:B3,0,MATCH(D1,A1:A3,0)),">0")"#);
    t.set("E2", r#"=SUMIFS(B1:B3,A1:A3,"a",OFFSET(B1:B3,0,MATCH(D1,A1:A3,0)),">0")"#);
    t.set("E3", r#"=COUNTIFS(A1:A3,"a",OFFSET(B1:B3,0,MATCH(D1,A1:A3,0)),">0")"#);
    t.set("E4", r#"=MAXIFS(B1:B3,OFFSET(B1:B3,0,MATCH(D1,A1:A3,0)),">0")"#);
    t.set("E5", r#"=MINIFS(B1:B3,OFFSET(B1:B3,0,MATCH(D1,A1:A3,0)),">0")"#);
    for cell in ["E1", "E2", "E3", "E4", "E5"] {
        assert_eq!(t.get(cell), Value::Error(CellError::NA), "{cell} should propagate #N/A");
    }
}

#[test]
fn array_if_dereferences_selected_blank_cells_to_zero() {
    let mut t = T::new();
    // A1:A4 are flags (1, 1, 1, 0); B1:B4 are (10, 20, <blank>, 99).
    t.set("A1", "1");
    t.set("A2", "1");
    t.set("A3", "1");
    t.set("A4", "0");
    t.set("B1", "10");
    t.set("B2", "20");
    t.set("B4", "99");
    // Array-mode IF selects {10, 20, 0, FALSE}: COUNT sees 3 numbers (including 0 from blank B3),
    // AVERAGE is (10 + 20 + 0) / 3 = 10, and STDEV.P is sqrt(((0)^2 + 10^2 + (-10)^2) / 3) = sqrt(200/3).
    t.set("D1", "=COUNT(IF(A1:A4=1,B1:B4))");
    t.set("D2", "=AVERAGE(IF(A1:A4=1,B1:B4))");
    t.set("D3", "=STDEV.P(IF(A1:A4=1,B1:B4))");
    assert_eq!(t.num("D1"), 3.0);
    assert_eq!(t.num("D2"), 10.0);
    assert!((t.num("D3") - (200.0_f64 / 3.0).sqrt()).abs() < 1e-12);
}

#[test]
fn binary_arithmetic_coerces_left_operand_before_right_error() {
    let mut t = T::new();
    t.set("A1", "no");
    t.set("B1", "=NA()");
    t.set("C1", "=A1-#REF!");
    t.set("C2", "=A1-B1");
    t.set("C3", "=A1+1/0");
    t.set("C4", "=(1/0)-#REF!");
    t.set("C5", "=1-#REF!");
    assert_eq!(t.get("C1"), Value::Error(CellError::Value));
    assert_eq!(t.get("C2"), Value::Error(CellError::Value));
    assert_eq!(t.get("C3"), Value::Error(CellError::Value));
    assert_eq!(t.get("C4"), Value::Error(CellError::Div0));
    assert_eq!(t.get("C5"), Value::Error(CellError::Ref));
}

#[test]
fn sum_and_average_prioritize_direct_expression_errors_over_range_errors() {
    let mut t = T::new();
    t.set("A1", "10");
    t.set("A2", "=1/0");
    t.set("B1", "=1/0");
    t.set("C1", "=#REF!");
    t.set("C2", "text");
    t.set("D1", "=SUM(A1:A2,#REF!,B1)");
    t.set("D2", "=AVERAGE(A1:A2,#REF!)");
    t.set("D3", "=SUM(C1,-C2)");
    t.set("D4", "=COUNT(A1:A2,#REF!)");
    t.set("D5", "=SUM(A1:A2,C1)");
    assert_eq!(t.get("D1"), Value::Error(CellError::Ref));
    assert_eq!(t.get("D2"), Value::Error(CellError::Ref));
    assert_eq!(t.get("D3"), Value::Error(CellError::Value));
    assert_eq!(t.num("D4"), 1.0);
    // Two range/cell references (no direct expression error): left-to-right range error wins.
    assert_eq!(t.get("D5"), Value::Error(CellError::Div0));
}

#[test]
fn shared_formula_eval_indexed_countif_and_indexed_filter_match_exact_semantics() {
    let mut t = T::new();
    for r in 1..=120u32 {
        t.set(&format!("A{r}"), &(r % 10).to_string());
        t.set(&format!("B{r}"), if r % 2 == 0 { "good" } else { "bad" });
        t.set(&format!("C{r}"), &(r * 10).to_string());
    }
    t.set("A121", "'5");
    t.set("B121", "good");
    t.set("C121", "9999");
    let base_cf = std::sync::Arc::new(gridcraft_formula::parse("COUNTIF($A$1:$A$121,A1)").unwrap());
    let base_flt = std::sync::Arc::new(gridcraft_formula::parse("INDEX(FILTER($C$1:$C$121,($A$1:$A$121=A1)*($B$1:$B$121=\"good\")),1)").unwrap());
    {
        let sh = t.wb.sheet_mut(0).unwrap();
        for r in 0..120u32 {
            sh.cells.set(CellRef::new(r, 3), Cell::formula(Formula::from_shared(std::sync::Arc::clone(&base_cf), r as i32, 0)));
            sh.cells.set(CellRef::new(r, 4), Cell::formula(Formula::from_shared(std::sync::Arc::clone(&base_flt), r as i32, 0)));
        }
    }
    t.calc.recalc_all(&mut t.wb);
    assert_eq!(t.num("D5"), 13.0);
    assert_eq!(t.num("D15"), 13.0);
    assert_eq!(t.num("D2"), 12.0);
    assert_eq!(t.num("E2"), 20.0);
    assert_eq!(t.num("E12"), 20.0);
    assert_eq!(t.get("E5"), Value::Error(CellError::Calc));
    t.set("F1", "=COUNTIFS($A$1:$A$121,5,$B$1:$B$121,\"good\")");
    t.set("F2", "=COUNTIFS($A$1:$A$121,2,$B$1:$B$121,\"good\")");
    assert_eq!(t.num("F1"), 1.0);
    assert_eq!(t.num("F2"), 12.0);
}

#[test]
fn shared_aggregate_filtered_div_applies_shift_identically_to_owned() {
    let mut t = T::new();
    for r in 2..=21u32 {
        t.set(&format!("A{r}"), if r % 5 == 2 { "3" } else { "1" });
        t.set(&format!("C{r}"), &(r * 10).to_string());
        t.set(&format!("D{r}"), &(r * 100).to_string());
        t.set(&format!("E{r}"), &(r * 1000).to_string());
    }
    let base = std::sync::Arc::new(gridcraft_formula::parse("AGGREGATE(14,6,C$2:C$21/($A$2:$A$21=3),1)").unwrap());
    {
        let sh = t.wb.sheet_mut(0).unwrap();
        for dc in 0..3i32 {
            sh.cells.set(CellRef::new(29, 6 + dc as u32), Cell::formula(Formula::from_shared(std::sync::Arc::clone(&base), 0, dc)));
        }
    }
    t.set("G31", "=AGGREGATE(14,6,C$2:C$21/($A$2:$A$21=3),1)");
    t.set("H31", "=AGGREGATE(14,6,D$2:D$21/($A$2:$A$21=3),1)");
    t.set("I31", "=AGGREGATE(14,6,E$2:E$21/($A$2:$A$21=3),1)");
    t.calc.recalc_all(&mut t.wb);
    assert_eq!([t.num("G30"), t.num("H30"), t.num("I30")], [170.0, 1700.0, 17000.0]);
    assert_eq!([t.num("G30"), t.num("H30"), t.num("I30")], [t.num("G31"), t.num("H31"), t.num("I31")]);
}

#[test]
fn shared_external_name_ignores_caller_shift() {
    use gridcraft_model::{ExternalBook, ExternalName, ExternalSheet};
    let mut t = T::new();
    let data = ExternalSheet {
        name: "Data".into(),
        cells: vec![(c("A1"), Value::Number(10.0)), (c("A2"), Value::Number(20.0)), (c("A3"), Value::Number(30.0))],
        refresh_error: false,
        missing: false,
    };
    let book2 = ExternalBook {
        sheets: vec![data],
        names: vec![ExternalName { name: "RelExt".into(), sheet: None, refers_to: "Data!A1".into() }],
        ..Default::default()
    };
    t.wb.external_books = vec![ExternalBook::default(), book2].into();
    t.set("B1", "1");
    t.set("B2", "2");
    t.set("B3", "3");
    let base_bare = std::sync::Arc::new(gridcraft_formula::parse("[2]!RelExt").unwrap());
    let base_plus = std::sync::Arc::new(gridcraft_formula::parse("B1+[2]!RelExt").unwrap());
    {
        let sh = t.wb.sheet_mut(0).unwrap();
        for dr in 0..3i32 {
            sh.cells.set(CellRef::new(dr as u32, 2), Cell::formula(Formula::from_shared(std::sync::Arc::clone(&base_bare), dr, 0)));
            sh.cells.set(CellRef::new(dr as u32, 3), Cell::formula(Formula::from_shared(std::sync::Arc::clone(&base_plus), dr, 0)));
        }
    }
    t.set("E1", "=[2]!RelExt");
    t.set("E2", "=[2]!RelExt");
    t.set("E3", "=[2]!RelExt");
    t.set("F1", "=B1+[2]!RelExt");
    t.set("F2", "=B2+[2]!RelExt");
    t.set("F3", "=B3+[2]!RelExt");
    t.calc.recalc_all(&mut t.wb);
    assert_eq!([t.num("C1"), t.num("C2"), t.num("C3")], [10.0, 10.0, 10.0]);
    assert_eq!([t.num("C1"), t.num("C2"), t.num("C3")], [t.num("E1"), t.num("E2"), t.num("E3")]);
    assert_eq!([t.num("D1"), t.num("D2"), t.num("D3")], [11.0, 12.0, 13.0]);
    assert_eq!([t.num("D1"), t.num("D2"), t.num("D3")], [t.num("F1"), t.num("F2"), t.num("F3")]);
}

#[test]
fn shared_if_family_shifted_off_grid_ref_returns_ref_error() {
    let mut t = T::new();
    t.set("A2", "x");
    t.set("B2", "5");
    let formulas = [
        ("C1", "SUMIFS(B2:B5,A2:A5,\"x\")"),
        ("C2", "COUNTIFS(A2:A5,\"x\")"),
        ("C3", "MAXIFS(B2:B5,A2:A5,\"x\")"),
        ("C4", "SUMIF(A2:A5,\"x\",B2:B5)"),
        ("C5", "COUNTIF(A2:A5,\"x\")"),
    ];
    {
        let sh = t.wb.sheet_mut(0).unwrap();
        for (at, text) in formulas {
            let base = std::sync::Arc::new(gridcraft_formula::parse(text).unwrap());
            sh.cells.set(c(at), Cell::formula(Formula::from_shared(base, -2, 0)));
        }
    }
    t.calc.recalc_all(&mut t.wb);
    for (at, text) in formulas {
        assert_eq!(t.get(at), Value::Error(CellError::Ref), "{at}: {text}");
    }
}

#[test]
fn getpivotdata_memoizes_failed_pivot_indexer_per_pass_and_invalidates_across_passes() {
    use gridcraft_model::{PIVOT_INDEXER, PivotDataCell, PivotField, PivotIndexError, PivotItemRef, PivotTable, PivotValue};
    use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};

    static CALLS: AtomicUsize = AtomicUsize::new(0);
    // 0 = Stale, 1 = Ok, 2 = Other
    static MODE: AtomicU8 = AtomicU8::new(0);

    fn test_indexer(_wb: &Workbook, _sheet: usize, pt: &PivotTable) -> Result<Vec<PivotDataCell>, PivotIndexError> {
        if pt.name != "__w5_memoize_pivot__" {
            return Err(PivotIndexError::Other("unmatched test pivot".into()));
        }
        CALLS.fetch_add(1, Ordering::SeqCst);
        match MODE.load(Ordering::SeqCst) {
            0 => Err(PivotIndexError::Stale),
            1 => Ok(vec![PivotDataCell {
                row: 1,
                col: 1,
                data_field: "Sales".into(),
                source_col: "Sales".into(),
                items: vec![PivotItemRef { field: "Region".into(), label: "West".into(), value: Value::text("West") }],
            }]),
            _ => Err(PivotIndexError::Other("broken source".into())),
        }
    }

    let _ = PIVOT_INDEXER.set(test_indexer);
    let mut t = T::new();
    {
        let sh = t.wb.sheet_mut(0).unwrap();
        sh.set_value(c("A1"), Value::text("Region"));
        sh.set_value(c("B1"), Value::text("Sales"));
        sh.set_value(c("A2"), Value::text("West"));
        sh.set_value(c("B2"), Value::Number(250.0));
        let pt = PivotTable {
            id: 1,
            name: "__w5_memoize_pivot__".into(),
            anchor: c("A1"),
            last_range: Some(gridcraft_core::RangeRef::new(c("A1"), c("B2"))),
            rows: vec![PivotField { source_col: "Region".into(), ..Default::default() }],
            values: vec![PivotValue { name: "Sales".into(), source_col: "Sales".into(), ..Default::default() }],
            ..Default::default()
        };
        sh.pivots.push(pt);
        for r in 0..40u32 {
            sh.cells.set(CellRef::new(r, 4), Cell::formula(Formula::new(r#"GETPIVOTDATA("Sales",$A$1,"Region","West")"#)));
        }
    }

    // Pass 1: Stale error must be memoized across all 40 formulas (1 indexer call, not 40),
    // leaving `pt.data_index` unpolluted (`None`).
    MODE.store(0, Ordering::SeqCst);
    CALLS.store(0, Ordering::SeqCst);
    t.calc.recalc_all(&mut t.wb);
    assert_eq!(CALLS.load(Ordering::SeqCst), 1, "stale pivot indexer must run at most once per pass");
    assert!(t.wb.sheet(0).unwrap().pivots[0].data_index.cells().is_none(), "stale failure must not pollute PivotLookup");
    for r in 0..40u32 {
        assert_eq!(t.wb.sheet(0).unwrap().value(CellRef::new(r, 4)), Value::Error(CellError::Ref));
    }

    // Pass 2: Other error must also be memoized once per pass and use sheet-scan fallback.
    MODE.store(2, Ordering::SeqCst);
    CALLS.store(0, Ordering::SeqCst);
    t.calc.recalc_all(&mut t.wb);
    assert_eq!(CALLS.load(Ordering::SeqCst), 1, "Other pivot indexer error must run at most once per pass");
    assert!(t.wb.sheet(0).unwrap().pivots[0].data_index.cells().is_none());
    for r in 0..40u32 {
        assert_eq!(t.wb.sheet(0).unwrap().value(CellRef::new(r, 4)), Value::Number(250.0));
    }

    // Pass 3: After source/report is fixed, the new pass retries cleanly, populates `data_index`,
    // and subsequent passes need 0 indexer calls.
    MODE.store(1, Ordering::SeqCst);
    CALLS.store(0, Ordering::SeqCst);
    t.calc.recalc_all(&mut t.wb);
    assert_eq!(CALLS.load(Ordering::SeqCst), 1);
    assert!(t.wb.sheet(0).unwrap().pivots[0].data_index.cells().is_some());
    for r in 0..40u32 {
        assert_eq!(t.wb.sheet(0).unwrap().value(CellRef::new(r, 4)), Value::Number(250.0));
    }
    t.calc.recalc_all(&mut t.wb);
    assert_eq!(CALLS.load(Ordering::SeqCst), 1, "populated data_index must skip indexer on later passes");
}

struct SpFixture {
    t: T,
    alice_qty: f64,
    alice_2026: f64,
    alice_count_2026: f64,
    blank_a_qty: f64,
    zero_a_qty: f64,
    alice_zero_f: f64,
    a_eq_zero_rows: f64,
}

fn build_sp_fixture() -> SpFixture {
    let mut t = T::new();
    t.set("A1", "Rep");
    t.set("B1", "Qty");
    t.set("C1", "Year1");
    t.set("D1", "Year2");
    t.set("E1", "Status");
    // Anchor used_range to row 120 so rows 101..=120 are trailing empty rows inside A:A / B:B.
    t.set("M120", "end");

    let mut fx = SpFixture {
        t,
        alice_qty: 0.0,
        alice_2026: 0.0,
        alice_count_2026: 0.0,
        blank_a_qty: 0.0,
        zero_a_qty: 0.0,
        alice_zero_f: 0.0,
        a_eq_zero_rows: 20.0, // rows 101..=120 have empty A (equals "" and 0)
    };
    for r in 2..=100u32 {
        let rep = match r % 5 {
            0 => "Alice",
            1 => "Bob",
            2 => "",
            3 => "0",
            _ => "Carol",
        };
        if !rep.is_empty() {
            fx.t.set(&format!("A{r}"), rep);
        }
        let qty = (r * 3) as f64;
        fx.t.set(&format!("B{r}"), &qty.to_string());
        let odd_f = if r % 2 == 1 {
            fx.t.set(&format!("F{r}"), &qty.to_string());
            qty
        } else {
            0.0
        };
        let y1 = if r % 3 == 0 { 2026 } else { 2025 };
        let y2 = if r % 4 == 0 { 2026 } else { 2024 };
        fx.t.set(&format!("C{r}"), &y1.to_string());
        fx.t.set(&format!("D{r}"), &y2.to_string());
        fx.t.set(&format!("E{r}"), if r % 7 == 0 { "Omitted" } else { "Active" });
        let yr_weight = f64::from(u8::from(y1 == 2026) + u8::from(y2 == 2026));
        match rep {
            "Alice" => {
                fx.alice_qty += odd_f;
                fx.alice_2026 += qty * yr_weight;
                fx.alice_count_2026 += yr_weight;
                fx.alice_zero_f += f64::from(u8::from(r % 2 == 0));
            }
            "" => {
                fx.blank_a_qty += odd_f;
                fx.zero_a_qty += odd_f;
                fx.a_eq_zero_rows += 1.0;
            }
            "0" => {
                fx.zero_a_qty += odd_f;
                fx.a_eq_zero_rows += 1.0;
            }
            _ => {}
        }
    }
    fx
}

#[test]
fn sumproduct_full_column_fast_path_preserves_excel_semantics() {
    let mut fx = build_sp_fixture();
    let t = &mut fx.t;
    // Repeat queries so 2nd+ calls build and use TextIndex / CriteriaNumberIndex / empty_eq_index.
    t.set("H1", r#"=SUMPRODUCT((A:A="Alice")*(F:F))"#);
    t.set("H2", r#"=SUMPRODUCT((A:A="Alice")*(F:F))"#);
    t.set("H3", r#"=SUMPRODUCT((A:A="Bob")*(F:F))"#);
    // Text header in B1 inside `*` must produce #VALUE! even when A1="Rep" != "Alice".
    t.set("H4", r#"=SUMPRODUCT((A:A="Alice")*(B:B))"#);
    // Comma-separated value column B:B with text header "Qty" in B1 ignores text as 0 (no #VALUE!).
    t.set("H5", r#"=SUMPRODUCT(B:B,(A:A="Alice")*((C:C=2026)+(D:D=2026)))"#);
    t.set("H6", r#"=SUMPRODUCT((A:A="Alice")*((C:C=2026)+(D:D=2026)))"#);
    // Blank = "" and Blank = 0 must include empty cells (and trailing empty rows for *5!).
    t.set("H7", r#"=SUMPRODUCT((A:A="")*(F:F))"#);
    t.set("H8", r#"=SUMPRODUCT((A:A=0)*(F:F))"#);
    t.set("H9", r#"=SUMPRODUCT((A:A="Alice")*(F:F=0))"#);
    t.set("H10", r#"=SUMPRODUCT((A:A=0)*5)"#);
    // Error propagation & mismatched shapes.
    t.set("H11", r#"=SUMPRODUCT((F:F)*(1/0))"#);
    t.set("H12", r#"=SUMPRODUCT(A1:A100,B1:B101)"#);
    // Unary -- coercion.
    t.set("H13", r#"=SUMPRODUCT(--(A:A="Alice"),F:F)"#);
    // Unary plus preserves the booleans, which SUMPRODUCT ignores in an array.
    t.set("H14", r#"=SUMPRODUCT(+(A:A="Alice"),F:F)"#);

    t.calc.recalc_all(&mut t.wb);
    assert_eq!(t.num("H1"), fx.alice_qty);
    assert_eq!(t.num("H2"), fx.alice_qty);
    assert_eq!(t.get("H4"), Value::Error(CellError::Value));
    assert_eq!(t.num("H5"), fx.alice_2026);
    assert_eq!(t.num("H6"), fx.alice_count_2026);
    assert_eq!(t.num("H7"), fx.blank_a_qty);
    assert_eq!(t.num("H8"), fx.zero_a_qty);
    assert_eq!(t.num("H9"), fx.alice_zero_f);
    assert_eq!(t.num("H10"), fx.a_eq_zero_rows * 5.0);
    assert_eq!(t.get("H11"), Value::Error(CellError::Div0));
    assert_eq!(t.get("H12"), Value::Error(CellError::Value));
    assert_eq!(t.num("H13"), fx.alice_qty);
    assert_eq!(t.num("H14"), 0.0);

    // Error cell on a non-matching row (row 3 has A3="0" != "Alice") must still propagate #N/A!
    t.set("F3", "=NA()");
    assert_eq!(t.get("H1"), Value::Error(CellError::NA));
    assert_eq!(t.get("H2"), Value::Error(CellError::NA));
}

#[test]
fn filter_full_column_empty_key_fast_path_preserves_excel_semantics() {
    let mut fx = build_sp_fixture();
    let t = &mut fx.t;
    t.set("J1", "ID");
    t.set("K1", "Flag");
    t.set("L1", "Out");
    for r in 2..=120u32 {
        t.set(&format!("J{r}"), &format!("id{r}"));
        t.set(&format!("K{r}"), if r % 2 == 0 { "good" } else { "bad" });
        t.set(&format!("L{r}"), &r.to_string());
    }
    // J:J has no empty cells -> FILTER with empty key Z1/Z2 returns #CALC! via empty_eq_positions.
    t.set("H14", r#"=IFERROR(INDEX(FILTER(L:L,(J:J=Z1)*(K:K="good")),1),"none")"#);
    t.set("H15", r#"=IFERROR(INDEX(FILTER(L:L,(J:J=Z2)*(K:K="good")),1),"none")"#);
    // A:A DOES have empty cells (row 2 has A2 empty and E2="Active") -> returns row 2's B2 (6).
    t.set("H16", r#"=INDEX(FILTER(B:B,(A:A=Z1)*(E:E="Active")),1)"#);
    t.set("H17", r#"=INDEX(FILTER(B:B,(A:A=Z2)*(E:E="Active")),1)"#);

    t.calc.recalc_all(&mut t.wb);
    assert_eq!(t.get("H14"), Value::text("none"));
    assert_eq!(t.get("H15"), Value::text("none"));
    assert_eq!(t.num("H16"), 6.0);
    assert_eq!(t.num("H17"), 6.0);
}

#[test]
fn filter_on_a_transition_sheet_matches_numeric_zero_against_text() {
    let mut t = T::new();
    set_transition(&mut t, true);
    t.set("A1", "yes");
    t.set("A2", "0");
    t.set("A64", "no");
    // Two calls in one pass let the ordinary text index warm up. That index cannot
    // find the second match: Lotus treats a text operand as zero against a number.
    for at in ["B1", "B2"] {
        t.set(at, r#"=INDEX(FILTER(SEQUENCE(64),A1:A64="yes"),2)"#);
    }
    t.calc.recalc_all(&mut t.wb);
    assert_eq!((t.num("B1"), t.num("B2")), (2.0, 2.0));
}

#[test]
fn countif_sumif_ifs_agree_between_scan_and_index_on_multichar_unicode_lowercase() {
    let mut t = T::new();
    for r in 1..=100u32 {
        t.set(&format!("A{r}"), if r <= 50 { "\u{0130}" } else { "x" });
        t.set(&format!("B{r}"), &r.to_string());
        t.set(&format!("C{r}"), if r <= 40 { "i" } else { "y" });
    }
    // 1st query scans; 2nd+ queries exercise TextIndex — all must agree on U+0130 `İ` <-> `i`.
    t.set("D1", r#"=COUNTIF(A1:A100,"i")"#);
    t.set("D2", r#"=COUNTIF(A1:A100,"i")"#);
    t.set("D3", r#"=SUMIF(A1:A100,"i",B1:B100)"#);
    t.set("D4", r#"=COUNTIFS(A1:A100,"i")"#);
    t.set("D5", r#"=COUNTIF(C1:C100,"İ")"#);
    t.set("D6", r#"=COUNTIF(C1:C100,"İ")"#);

    t.calc.recalc_all(&mut t.wb);
    assert_eq!(t.num("D1"), 50.0);
    assert_eq!(t.num("D2"), 50.0);
    assert_eq!(t.num("D3"), (1..=50).sum::<u32>() as f64);
    assert_eq!(t.num("D4"), 50.0);
    assert_eq!(t.num("D5"), 40.0);
    assert_eq!(t.num("D6"), 40.0);
}
