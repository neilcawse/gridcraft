use crate::Arg;
use crate::util::testutil::*;
use gridcraft_core::{Array, CellError, DateSystem, Value, date::serial_from_ymd};

fn d(y: i64, m: i64, dd: i64) -> Arg {
    n(serial_from_ymd(DateSystem::D1900, y, m, dd).unwrap())
}

#[test]
fn tvm() {
    close_tol(ev("PMT", vec![n(0.08 / 12.0), n(10.0), n(10000.0)]), -1037.032089, 1e-9);
    close_tol(ev("PMT", vec![n(0.06 / 12.0), n(216.0), n(0.0), n(50000.0)]), -129.0811609, 1e-9);
    close(ev("PMT", vec![n(0.0), n(10.0), n(1000.0)]), -100.0);
    is_err(ev("PMT", vec![n(0.1), n(0.0), n(1000.0)]), CellError::Num);
    close_tol(ev("FV", vec![n(0.06 / 12.0), n(10.0), n(-200.0), n(-500.0), n(1.0)]), 2581.403374, 1e-9);
    close_tol(ev("FV", vec![n(0.01), n(12.0), n(-1000.0)]), 12682.50301, 1e-9);
    close(ev("FV", vec![n(0.0), n(10.0), n(-100.0)]), 1000.0);
    close_tol(ev("PV", vec![n(0.08 / 12.0), n(240.0), n(500.0)]), -59777.14585, 1e-9);
    close_tol(ev("NPER", vec![n(0.01), n(-100.0), n(-1000.0), n(10000.0), n(1.0)]), 59.6738657, 1e-8);
    close_tol(ev("NPER", vec![n(0.01), n(-100.0), n(-1000.0), n(10000.0)]), 60.0821229, 1e-8);
    close_tol(ev("NPER", vec![n(0.01), n(-100.0), n(-1000.0)]), -9.57859404, 1e-8);
    close_tol(ev("IPMT", vec![n(0.1 / 12.0), n(1.0), n(36.0), n(8000.0)]), -66.66666667, 1e-9);
    close_tol(ev("IPMT", vec![n(0.1), n(3.0), n(3.0), n(8000.0)]), -292.4471299, 1e-9);
    is_err(ev("IPMT", vec![n(0.1), n(4.0), n(3.0), n(8000.0)]), CellError::Num);
    close_tol(ev("PPMT", vec![n(0.1 / 12.0), n(1.0), n(24.0), n(2000.0)]), -75.62318601, 1e-9);
    close_tol(ev("PPMT", vec![n(0.08), n(10.0), n(10.0), n(200000.0)]), -27598.05346, 1e-9);
    close_tol(ev("RATE", vec![n(48.0), n(-200.0), n(8000.0)]), 0.0077014725, 1e-7);
    close_tol(ev("CUMIPMT", vec![n(0.09 / 12.0), n(360.0), n(125000.0), n(13.0), n(24.0), n(0.0)]), -11135.23213, 1e-9);
    close_tol(ev("CUMIPMT", vec![n(0.09 / 12.0), n(360.0), n(125000.0), n(1.0), n(1.0), n(0.0)]), -937.5, 1e-9);
    close_tol(ev("CUMPRINC", vec![n(0.09 / 12.0), n(360.0), n(125000.0), n(13.0), n(24.0), n(0.0)]), -934.1071234, 1e-9);
    close_tol(ev("CUMPRINC", vec![n(0.09 / 12.0), n(360.0), n(125000.0), n(1.0), n(1.0), n(0.0)]), -68.27827118, 1e-9);
    is_err(ev("CUMIPMT", vec![n(0.0), n(360.0), n(125000.0), n(1.0), n(1.0), n(0.0)]), CellError::Num);
    is_err(ev("CUMIPMT", vec![n(0.01), n(360.0), n(125000.0), n(1.0), n(1.0), n(2.0)]), CellError::Num);
}

/// XIRR of `values` on `dates`, with an optional guess, as a number or an error.
fn xirr_of(values: &[f64], dates: &[f64], guess: Option<f64>) -> Value {
    let mut args = vec![rf(col(values)), rf(col(dates))];
    args.extend(guess.map(n));
    ev("XIRR", args)
}

#[track_caller]
fn xirr_is(values: &[f64], dates: &[f64], guess: Option<f64>, expected: f64) {
    assert_eq!(xirr_of(values, dates, guess), Value::Number(expected), "XIRR{values:?} {dates:?} {guess:?}");
}

fn irr_of(values: &[f64], guess: Option<f64>) -> Value {
    let mut args = vec![rf(col(values))];
    args.extend(guess.map(n));
    ev("IRR", args)
}

/// Expected values observed in Excel 365 with these synthetic inputs. XIRR matches bit for
/// bit: its answer is a bisection midpoint, about 1e-8 from the exact root.
#[test]
fn xirr_follows_excel_bisection() {
    let (b, y1, y2) = (43831.0, 44196.0, 44561.0);
    // Root 10%: the bracket and so the answer depend on the guess, not on the flows.
    xirr_is(&[-100.0, 110.0], &[b, y1], None, 0.099_999_994_039_535_52);
    xirr_is(&[-100.0, 121.0], &[b, y2], None, 0.099_999_994_039_535_52);
    xirr_is(&[-100.0, 110.0], &[b, y1], Some(0.0), 0.099_999_995_117_187_5);
    xirr_is(&[-100.0, 110.0], &[b, y1], Some(0.25), 0.099_999_997_764_825_82);
    xirr_is(&[-100.0, 110.0], &[b, y1], Some(5.0), 0.100_000_002_421_438_7);
    xirr_is(&[-100.0, 60.0, 60.0], &[b, y1, y2], None, 0.130_662_387_609_481_82);
    xirr_is(&[-100.0, 150.0], &[b, y1], None, 0.499_999_994_039_535_54);
    // Fractional dates are truncated.
    xirr_is(&[-100.0, 60.0, 60.0], &[b, y1 + 0.9, y2 + 0.2], None, 0.130_662_387_609_481_82);
    // Negative roots: minus the guess, then halfway to -100% each step.
    xirr_is(&[-100.0, 73.0], &[b, y1], None, -0.269_999_996_572_733);
    xirr_is(&[-100.0, 13.0], &[b, y1], None, -0.870_000_001_043_081_1);
    xirr_is(&[-100.0, 1e-29], &[b, 45658.0], None, -0.999_999_359_104_708);
    // A guess of 100% or more steps through rates below -100% (whole years only).
    xirr_is(&[-100.0, -50.0, 10.0], &[b, y1, y2], Some(2.0), -1.653_112_880_885_601);
    xirr_is(&[-100.0, -50.0, 10.0], &[b, y1, y2], Some(-0.3), -0.846_887_112_781_405_5);
    is_err(xirr_of(&[-100.0, -50.0, 10.0], &[b, y1, y2], Some(1.0)), CellError::Num);
    // One-day spans.
    xirr_is(&[-100.0, 100.01], &[b, b + 1.0], None, 0.037_172_409_892_082_23);
    xirr_is(&[-100.0, 99.99], &[b, b + 1.0], None, -0.035_843_667_387_962_34);
    xirr_is(&[-100.0, 110.0], &[b, b + 1.0], None, 1_283_305_579_426_611.5);
    // A leading zero cash flow scales the residual to 0: Excel halves the guess to a tiny
    // number whatever the flows (observed), and a negative guess is #NUM!.
    let z = [0.0, -100.0, 110.0];
    let zd = [b, y1, y2];
    xirr_is(&z, &zd, None, 2.980_232_238_769_531_4e-9);
    xirr_is(&z, &zd, Some(0.2), 2.980_232_238_769_531_4e-9);
    xirr_is(&z, &zd, Some(0.0), 4.882_812_5e-9);
    xirr_is(&z, &zd, Some(5.0), 4.656_612_873_077_392_6e-9);
    xirr_is(&[0.0, -100.0, 50.0], &zd, None, 2.980_232_238_769_531_4e-9);
    is_err(xirr_of(&z, &zd, Some(-0.5)), CellError::Num);
    // Dates before the first are allowed (time runs from the first date); in the second
    // case the search finds no sign change.
    xirr_is(&[-2416.93, 447.77, 1743.6], &[44331.0, 44498.0, 43849.0], None, -0.974_587_937_071_919_6);
    is_err(xirr_of(&[-100.0, 60.0, 60.0], &[b, b - 365.0, y2], None), CellError::Num);
    // A negative guess never reaches a positive root; a guess at or below -1 is #NUM!.
    is_err(xirr_of(&[-100.0, 110.0], &[b, y1], Some(-0.1)), CellError::Num);
    is_err(xirr_of(&[-100.0, 60.0, 60.0], &[b, y1, y2], Some(-1.0)), CellError::Num);
    // Two roots with the guess outside them; all dates the same.
    is_err(xirr_of(&[-100.0, 300.0, -210.0], &[b, y1, y2], None), CellError::Num);
    is_err(xirr_of(&[-100.0, 60.0, 60.0], &[b, b, b], None), CellError::Num);
}

/// IRR follows Excel's answers to about 1e-12 and its #NUM! cases.
#[test]
fn irr_follows_excel() {
    assert_eq!(irr_of(&[-100.0, 110.0], None), Value::Number(0.100_000_000_000_000_09));
    close_tol(irr_of(&[-0.0001, 0.0, 0.0, 0.0, 100.0], None), 30.622_776_600_497_09, 1e-9);
    let mut late = vec![-100.0];
    late.extend([0.0; 19]);
    late.push(1e-5);
    is_err(irr_of(&late, None), CellError::Num);
    // ...but from a guess just above -100% Newton creeps down to the root.
    let mut late18 = vec![-100.0];
    late18.extend([0.0; 18]);
    late18.push(1e-5);
    close_tol(irr_of(&late18, Some(-0.99)), -0.571_866_760_128_087_4, 1e-9);
    close_tol(irr_of(&[-100.0, 300.0, -210.0], Some(0.9)), 0.887_298_334_620_741_5, 1e-12);
    is_err(irr_of(&[-100.0, 60.0, 60.0], Some(-1.0)), CellError::Value);
    close_tol(irr_of(&[-100.0, 60.0, 60.0], Some(-0.999_999)), 0.130_662_386_291_807_5, 1e-12);
    // A small Newton step alone is not convergence when cancellation leaves a large scaled residual.
    close_tol(irr_of(&[-1e-9, 1.0, -1e8], None), 112_701_664.379_258_29, 1e-8);
    // An exact repeated root at the starting guess (zero slope) is the answer, as in Excel.
    assert_eq!(irr_of(&[1.0, -2.0, 1.0], Some(0.0)), Value::Number(0.0));
    assert_eq!(irr_of(&[-1.0, 3.0, -3.0, 1.0], Some(0.0)), Value::Number(0.0));
    close_tol(irr_of(&[1.0, -2.0, 1.0], None), 1.09e-7, 1e-7);
}

/// RATE with the given arguments, as a number or an error.
fn rate_of(args: &[f64]) -> Value {
    ev("RATE", args.iter().map(|x| n(*x)).collect())
}

#[track_caller]
fn rate_is(args: &[f64], expected: f64) {
    close_tol(rate_of(args), expected, 1e-15);
}

/// Expected values observed in Excel 365 with these synthetic inputs.
#[test]
fn rate_follows_excel_iteration() {
    // No payments and a zero future value: the answer is -100%, which the iteration
    // approaches without reaching. Excel returns the last iterate, bit for bit.
    rate_is(&[5.0, 0.0, -100.0, 0.0], -0.999_999_409_145_182_5);
    rate_is(&[3.0, 0.0, -50.0, 0.0], -0.999_999_744_782_979_9);
    rate_is(&[10.0, 0.0, -1.0, 0.0], -0.999_998_741_101_371_3);
    rate_is(&[5.0, 0.0, -100.0, 0.0, 0.0, 0.5], -0.999_999_408_783_809_4);
    rate_is(&[5.0, 0.0, -100.0, 0.0, 0.0, -0.99], -0.999_999_411_730_630_3);
    // Second starting point goes the other way when the equation is positive at the guess.
    rate_is(&[5.0, 0.0, 100.0, 0.0], -0.999_999_409_810_240_3);
    rate_is(&[5.0, 0.0, -100.0, 1e-29], -0.999_999_260_333_075_4);
    rate_is(&[5.0, 0.0, -100.0, 1e4], 1.511_886_431_510_563_3);
    rate_is(&[4.0, 0.0, -1.0, 100.0], 2.162_277_660_168_009);
    // Within 1e-7 by step but not by value: Excel keeps going.
    rate_is(&[5.0, 0.0, -1e25, 0.0], -0.999_999_628_525_605_1);
    // 200 steps without converging: the last iterate when it is within 1e-4, else #NUM!.
    rate_is(&[20.0, 0.0, -1.0, 0.0], -0.999_112_071_912_539_3);
    rate_is(&[36.0, 0.0, -1.0, 0.0, 0.0, -0.994], -0.999_875_315_309_626_9);
    is_err(rate_of(&[12.0, 0.0, -1.0, 0.0]), CellError::Num);
    is_err(rate_of(&[25.0, 0.0, -1.0, 0.0]), CellError::Num);
    is_err(rate_of(&[20.0, 0.0, -1e60, 0.0]), CellError::Num);
    // Large rates the iteration can't reach are #NUM! in Excel.
    is_err(rate_of(&[4.0, 0.0, -0.0001, 100.0]), CellError::Num);
    is_err(rate_of(&[5.0, 0.0, -100.0, 1e5]), CellError::Num);
    is_err(rate_of(&[10.0, -300.0, 1000.0]), CellError::Num);
    // ...but are found from a closer guess.
    rate_is(&[4.0, 0.0, -0.1, 100.0, 0.0, 4.0], 4.623_413_251_903_489);
    close_tol(rate_of(&[10.0, -300.0, 1000.0, 0.0, 0.0, 0.3]), 0.273_198_424_105_560_4, 1e-12);
    // Converging on a rate at or below -100% (or within 1e-7 of it) is #NUM!.
    is_err(rate_of(&[1.0, 0.0, -1.0, 0.0]), CellError::Num);
    is_err(rate_of(&[10.0, -1000.0, 1000.0]), CellError::Num);
    is_err(rate_of(&[1.0, 0.0, -100.0, 1e-5]), CellError::Num);
    rate_is(&[1.0, 0.0, -100.0, 2e-5], -0.999_999_8);
    is_err(rate_of(&[5.0, 0.0, -1e30, 0.0]), CellError::Num);
    is_err(rate_of(&[0.5, 0.0, -1.0, 0.0]), CellError::Num);
    // A value that never gets near zero is #NUM!, however small the step.
    is_err(rate_of(&[4.0, 0.0, 100.0, 100.0]), CellError::Num);
    is_err(rate_of(&[4.0, 0.0, -1e-12, 1e-6]), CellError::Num);
    rate_is(&[4.0, 0.0, -1e-14, 1e-8], 0.099_000_000_283_235_72);
    // Subnormal steps are flushed to zero.
    rate_is(&[3.0, 0.0, -1e-305, 0.0], 0.101);
    is_err(rate_of(&[4.0, 0.0, 0.0, 100.0]), CellError::Num);
    // Guess at or below -1 is #VALUE!; type is 0 or anything else (1).
    is_err(rate_of(&[10.0, -100.0, 1000.0, 0.0, 0.0, -1.0]), CellError::Value);
    is_err(rate_of(&[0.0, -100.0, 1000.0]), CellError::Num);
    // Excel does not step the second point back to -1: a fractional nper with a guess near -1 is #NUM!
    // even though a root exists at -0.99, and the same case from a guess of -0.99 finds it.
    is_err(rate_of(&[0.5, 0.0, -1.0, 0.1, 0.0, -0.9995]), CellError::Num);
    is_err(rate_of(&[0.5, 0.0, -1.0, 0.1, 0.0, -0.5]), CellError::Num);
    close_tol(rate_of(&[0.5, 0.0, -1.0, 0.1, 0.0, -0.99]), -0.99, 1e-7);
    assert_eq!(rate_of(&[10.0, -100.0, 1000.0, 0.0, 2.0]), rate_of(&[10.0, -100.0, 1000.0, 0.0, 1.0]));
    // Ordinary loans, and large amounts that can't get within 1e-7 of zero.
    close_tol(rate_of(&[360.0, -1000.0, 150000.0]), 0.005_850_253_376_759_637, 1e-11);
    close_tol(rate_of(&[360.0, -1000.0, 150000.0, 0.0, 1.0]), 0.005_898_953_457_098_463, 1e-11);
    close_tol(rate_of(&[1000.0, -1e6, 1e8]), 0.009_999_522_655_994_865, 1e-12);
    close_tol(rate_of(&[360.0, -1e9, 1.5e11]), 0.005_850_253_376_759_668, 1e-12);
    close_tol(rate_of(&[10.0, -50.0, 1000.0]), -0.109_560_293_684_682_5, 1e-14);
    // Roots at 0% come out as rounding noise in both, so only the absolute size matters.
    match rate_of(&[10.0, -100.0, 1000.0]) {
        Value::Number(x) => assert!(x.abs() < 1e-8, "{x}"),
        other => panic!("{other:?}"),
    }
}

/// PMT within about 4 ULPs of Excel's (Value2 of synthetic probes; libm differs by an ULP across
/// platforms). The old `(1 + rate)^nper` form was 25 to 91 ULPs off on these, enough to flip a loan schedule's final `IF(p - SUM(r) > 0, ...)`.
#[test]
fn pmt_matches_excel_within_a_few_ulps() {
    for (rate, nper, pv, fv, typ, excel) in [
        (0.141 / 12.0, 12.0, -4653300.0, 0.0, 0.0, 418025.37230211904),
        (0.005716666666666666, 26.0, 42678411.0, -26010.62, 0.0, -1770235.3828507778),
        (0.012164, 29.0, 16722649.0, 0.0, 1.0, -679516.0784762775),
        (0.009916666666666666, 5.0, 8590842.8, 0.0, 0.0, -1769620.32624324),
        (0.011158333333333333, 36.0, 21457108.0, 49218.26, 1.0, -720095.3912155787),
        (-0.5, 2.5, 100.0, 0.0, 0.0, -10.736861692729645),
    ] {
        let got = ev("PMT", vec![n(rate), n(nper), n(pv), n(fv), n(typ)]);
        close_tol(got, excel, 1e-15);
    }
}

/// Edge cases observed in Excel: a rate of -1 or less is #NUM!, a huge nper leaves -pv*rate, and a
/// tiny rate no longer loses its low digits in 1 + rate.
#[test]
fn pmt_edge_cases_follow_excel() {
    is_err(ev("PMT", vec![n(-2.0), n(3.0), n(100.0)]), CellError::Num);
    is_err(ev("PMT", vec![n(-1.0), n(3.0), n(100.0)]), CellError::Num);
    is_err(ev("PMT", vec![n(-2.0), n(2.5), n(100.0)]), CellError::Num);
    assert_eq!(ev("PMT", vec![n(0.1), n(10000.0), n(100.0)]), Value::Number(-10.0));
    assert_eq!(ev("PMT", vec![n(5.0), n(1000.0), n(100.0)]), Value::Number(-500.0));
    assert_eq!(ev("PMT", vec![n(1e-300), n(10.0), n(100.0)]), Value::Number(-10.0));
    close_tol(ev("PMT", vec![n(1e-12), n(10.0), n(100.0)]), -10.000000000055001, 1e-15);
    close_tol(ev("PMT", vec![n(1e-300), n(10.0), n(1e12)]), -1e11, 1e-15);
    close_tol(ev("PMT", vec![n(-0.999), n(5.0), n(100.0)]), -9.990_000_000_000_092e-14, 1e-15);
    close_tol(ev("PMT", vec![n(0.05), n(-10.0), n(100.0)]), 7.950_457_496_545_667, 1e-15);
    close_tol(ev("PMT", vec![n(-1e-17), n(1.0), n(1e18), n(-1e18)]), 10.0, 1e-9);
    close_tol(ev("PMT", vec![n(-0.5), n(60.0), n(1e18)]), -0.433_680_868_994_201_8, 1e-6);
    close_tol(ev("PMT", vec![n(0.05), n(10.0), n(100.0), n(50.0), n(1.0)]), -16.119701185541427, 1e-15);
}

#[test]
fn blank_cash_flows_follow_excel_for_xirr_and_xnpv() {
    // Each result below was observed in Excel on a synthetic workbook: five rows, the first
    // four -10000, 2750, 4250, 3250 on 39448, 39508, 39751, 39859; the last row varies.
    let dates = col(&[39448.0, 39508.0, 39751.0, 39859.0, 39904.0]);
    let gap = arr([39448.0, 39508.0, 39751.0, 39859.0].iter().map(|x| vec![nv(*x)]).chain([vec![Value::Empty]]).collect());
    let flows = |last: Value| arr([-10000.0, 2750.0, 4250.0, 3250.0].iter().map(|x| vec![nv(*x)]).chain([vec![last]]).collect());
    let rate = 0.033791377645041754;
    // XIRR: a blank value counts as 0 and a blank date is ignored when its value is blank or 0. The answer is a bisection midpoint, within about 1e-8 of the exact rate.
    close_tol(ev("XIRR", vec![rf(flows(Value::Empty)), rf(dates.clone())]), rate, 1e-7);
    close_tol(ev("XIRR", vec![rf(flows(nv(0.0))), rf(dates.clone())]), rate, 1e-7);
    close_tol(ev("XIRR", vec![rf(flows(Value::Empty)), rf(gap.clone())]), rate, 1e-7);
    close_tol(ev("XIRR", vec![rf(flows(nv(0.0))), rf(gap.clone())]), rate, 1e-7);
    is_err(ev("XIRR", vec![rf(flows(nv(2750.0))), rf(gap.clone())]), CellError::Num);
    is_err(ev("XIRR", vec![rf(flows(tv("-"))), rf(dates.clone())]), CellError::Value);
    // XNPV is strict: a blank value is #NUM! where 0 is a number.
    close_tol(ev("XNPV", vec![n(0.09), rf(flows(nv(0.0))), rf(dates.clone())]), -382.66, 1e-2);
    is_err(ev("XNPV", vec![n(0.09), rf(flows(Value::Empty)), rf(dates.clone())]), CellError::Num);
    is_err(ev("XNPV", vec![n(0.09), rf(flows(nv(0.0))), rf(gap.clone())]), CellError::Num);
    is_err(ev("XNPV", vec![n(0.09), rf(flows(Value::Empty)), rf(gap.clone())]), CellError::Num);
    is_err(ev("XNPV", vec![n(0.09), rf(flows(nv(2750.0))), rf(gap)]), CellError::Num);
    is_err(ev("XNPV", vec![n(0.09), rf(flows(tv("-"))), rf(dates.clone())]), CellError::Num);
    // In the first row a blank value or date is #VALUE! for XNPV; XIRR reads a blank date there as day 0.
    let first_row = |value: Value, date: Value| {
        let cells = |x: Value, rest: [f64; 4]| arr(std::iter::once(vec![x]).chain(rest.iter().map(|y| vec![nv(*y)])).collect());
        (rf(cells(value, [2750.0, 4250.0, 3250.0, 500.0])), rf(cells(date, [39508.0, 39751.0, 39859.0, 39904.0])))
    };
    let (v0, d0) = first_row(Value::Empty, nv(39448.0));
    is_err(ev("XNPV", vec![n(0.09), v0, d0]), CellError::Value);
    let (v0, d0) = first_row(nv(0.0), Value::Empty);
    is_err(ev("XNPV", vec![n(0.09), v0, d0]), CellError::Value);
    let (v0, d0) = first_row(nv(-10000.0), Value::Empty);
    is_err(ev("XNPV", vec![n(0.09), v0.clone(), d0.clone()]), CellError::Value);
    close_tol(ev("XIRR", vec![v0, d0]), 0.000_664_654_374_122_619_6, 1e-7);
}

#[test]
fn cash_flows() {
    close_tol(ev("NPV", vec![n(0.1), n(-10000.0), n(3000.0), n(4200.0), n(6800.0)]), 1188.443412, 1e-9);
    close_tol(ev("NPV", vec![n(0.08), rf(col(&[8000.0, 9200.0, 10000.0, 12000.0, 14500.0]))]), 41922.06155, 1e-9);
    is_err(ev("NPV", vec![n(-1.0), n(1.0)]), CellError::Div0);
    let flows = col(&[-70000.0, 12000.0, 15000.0, 18000.0, 21000.0]);
    close_tol(ev("IRR", vec![rf(flows)]), -0.021244848, 1e-7);
    close_tol(ev("IRR", vec![rf(col(&[-70000.0, 12000.0, 15000.0, 18000.0, 21000.0, 26000.0]))]), 0.086630948, 1e-7);
    close_tol(ev("IRR", vec![rf(col(&[-70000.0, 12000.0, 15000.0])), n(-0.1)]), -0.44350694, 1e-7);
    is_err(ev("IRR", vec![rf(col(&[1.0, 2.0]))]), CellError::Num);
    // An error among the values is #VALUE! (Excel's cached result in a public test workbook).
    let with_ref = arr(vec![vec![nv(-6295.0)], vec![Value::Error(CellError::Ref)], vec![nv(4_177_441.0)]]);
    is_err(ev("IRR", vec![rf(with_ref)]), CellError::Value);
    let vals = col(&[-10000.0, 2750.0, 4250.0, 3250.0, 2750.0]);
    let dates = col(&[39448.0, 39508.0, 39751.0, 39859.0, 39904.0]);
    close_tol(ev("XNPV", vec![n(0.09), rf(vals.clone()), rf(dates.clone())]), 2086.647602, 1e-9);
    close_tol(ev("XIRR", vec![rf(vals.clone()), rf(dates)]), 0.373362535, 1e-7);
    is_err(ev("XNPV", vec![n(0.09), rf(vals), rf(col(&[1.0, 2.0]))]), CellError::Num);
    let dates = rf(row(&[1.0, 101.0, 366.0]));
    let values = rf(arr(vec![vec![nv(-100.0), Value::Empty, nv(120.0)]]));
    close_tol(ev("XIRR", vec![values, dates.clone()]), 0.2, 1e-8);
    let positive = rf(arr(vec![vec![nv(100.0), Value::Empty, nv(120.0)]]));
    is_err(ev("XIRR", vec![positive, dates]), CellError::Num);
    let m = col(&[-120000.0, 39000.0, 30000.0, 21000.0, 37000.0, 46000.0]);
    close_tol(ev("MIRR", vec![rf(m), n(0.1), n(0.12)]), 0.1260943, 1e-6);
    close_tol(ev("MIRR", vec![rf(col(&[-120000.0, 39000.0, 30000.0, 21000.0])), n(0.1), n(0.12)]), -0.048044655, 1e-7);
    is_err(ev("MIRR", vec![rf(col(&[1.0, 2.0])), n(0.1), n(0.1)]), CellError::Div0); // Excel 365 gives -1 when every flow is negative: the positive flows are worth nothing.
    close_tol(ev("MIRR", vec![rf(col(&[-10000.0, -3400.0, -6500.0, -1000.0])), n(0.07), n(0.01)]), -1.0, 1e-12);
    close(ev("FVSCHEDULE", vec![n(1.0), av(row(&[0.09, 0.11, 0.1]))]), 1.33089);
    close(ev("EFFECT", vec![n(0.0525), n(4.0)]), 0.0535426673707584);
    is_err(ev("EFFECT", vec![n(-0.1), n(4.0)]), CellError::Num);
    close_tol(ev("NOMINAL", vec![n(0.053543), n(4.0)]), 0.052500319, 1e-8);
    close_tol(ev("ISPMT", vec![n(0.1 / 12.0), n(0.0), n(36.0), n(8000000.0)]), -66666.66667, 1e-9);
    is_err(ev("ISPMT", vec![n(0.1), n(1.0), n(0.0), n(1.0)]), CellError::Div0);
    close_tol(ev("PDURATION", vec![n(0.025), n(2000.0), n(2200.0)]), 3.859866163, 1e-9);
    is_err(ev("PDURATION", vec![n(0.0), n(2000.0), n(2200.0)]), CellError::Num);
    close_tol(ev("RRI", vec![n(96.0), n(10000.0), n(11000.0)]), 0.0009933, 1e-4);
    close(ev("DOLLARDE", vec![n(1.02), n(16.0)]), 1.125);
    close(ev("DOLLARDE", vec![n(1.1), n(32.0)]), 1.3125);
    close(ev("DOLLARFR", vec![n(1.125), n(16.0)]), 1.02);
    close(ev("DOLLARFR", vec![n(1.125), n(32.0)]), 1.04);
    is_err(ev("DOLLARDE", vec![n(1.02), n(0.0)]), CellError::Div0);
    is_err(ev("DOLLARDE", vec![n(1.02), n(-1.0)]), CellError::Num);
}

/// Excel does not read a Boolean guess as 1/0: `XIRR(..., TRUE)` and `XIRR(..., FALSE)` are
/// #VALUE!, from a literal and from a reference alike, while a numeric guess still solves (#4045).
#[test]
fn xirr_rejects_a_boolean_guess() {
    let flows = || rf(col(&[-100.0, 110.0]));
    let dates = || rf(col(&[1.0, 366.0]));
    is_err(ev("XIRR", vec![flows(), dates(), b(true)]), CellError::Value);
    is_err(ev("XIRR", vec![flows(), dates(), b(false)]), CellError::Value);
    is_err(ev("XIRR", vec![flows(), dates(), Arg::reference(Value::Bool(true))]), CellError::Value);
    is_err(ev("XIRR", vec![flows(), dates(), Arg::reference(Value::Bool(false))]), CellError::Value);
    close_tol(ev("XIRR", vec![flows(), dates(), n(0.1)]), 0.0999999, 1e-6);
}

#[test]
fn xirr_and_xnpv_follow_excel_coercion_and_date_rules() {
    let bv = [-10000.0, 2750.0, 4250.0, 3250.0, 2750.0];
    let bd = [39448.0, 39508.0, 39751.0, 39859.0, 39904.0];
    let col_vals = |data: Vec<Value>| Value::Array(std::sync::Arc::new(Array::new(data.len(), 1, data).unwrap()));
    let base_v = || bv.iter().copied().map(Value::Number).collect::<Vec<_>>();
    let base_d = || bd.iter().copied().map(Value::Number).collect::<Vec<_>>();

    // XIRR: trailing (Empty, Empty), (Empty, date), (0, Empty), and mid (Empty, Empty) match base.
    for (extra_v, extra_d) in [
        (Value::Empty, Value::Empty),
        (Value::Empty, Value::Number(40000.0)),
        (Value::Number(0.0), Value::Empty),
        (Value::Empty, Value::Number(39000.0)),
        (Value::Number(0.0), Value::Number(0.0)),
        (Value::Number(0.0), Value::Number(1.0)),
    ] {
        let mut v = base_v();
        let mut d = base_d();
        v.push(extra_v);
        d.push(extra_d);
        close_tol(ev("XIRR", vec![rf(col_vals(v.clone())), rf(col_vals(d.clone()))]), 0.3733625352382659, 1e-7);
        // XNPV rejects any trailing blank cell or date < d0 with #NUM!.
        is_err(ev("XNPV", vec![n(0.09), rf(col_vals(v)), rf(col_vals(d))]), CellError::Num);
    }

    // XIRR: numeric text in values and ISO date text in dates coerce; XNPV rejects both with #NUM!.
    {
        let mut v = base_v();
        let mut d = base_d();
        v.push(Value::text("100"));
        d.push(Value::Number(40000.0));
        close_tol(ev("XIRR", vec![rf(col_vals(v.clone())), rf(col_vals(d.clone()))]), 0.3839303553104402, 1e-7);
        is_err(ev("XNPV", vec![n(0.09), rf(col_vals(v)), rf(col_vals(d))]), CellError::Num);
    }
    {
        let mut v = base_v();
        let mut d = base_d();
        v.push(Value::Number(100.0));
        d.push(Value::text("2009-06-01"));
        close_tol(ev("XIRR", vec![rf(col_vals(v.clone())), rf(col_vals(d.clone()))]), 0.3842637240886688, 1e-7);
        is_err(ev("XNPV", vec![n(0.09), rf(col_vals(v)), rf(col_vals(d))]), CellError::Num);
    }

    // XIRR: non-numeric text (including "", "abc", "-") and booleans return #VALUE! (even with blank value/date).
    for (extra_v, extra_d) in [
        (Value::text("abc"), Value::Number(40000.0)),
        (Value::text(""), Value::Number(40000.0)),
        (Value::text("-"), Value::Empty),
        (Value::Bool(true), Value::Number(40000.0)),
        (Value::Number(100.0), Value::Bool(true)),
        (Value::Empty, Value::text("abc")),
        (Value::Number(0.0), Value::text("abc")),
    ] {
        let mut v = base_v();
        let mut d = base_d();
        v.push(extra_v);
        d.push(extra_d);
        is_err(ev("XIRR", vec![rf(col_vals(v.clone())), rf(col_vals(d.clone()))]), CellError::Value);
        is_err(ev("XNPV", vec![n(0.09), rf(col_vals(v)), rf(col_vals(d))]), CellError::Num);
    }

    // XIRR: error propagation even when paired with Empty; negative date -> #NUM!; non-zero flow with blank date -> #NUM!.
    {
        let mut v = base_v();
        let mut d = base_d();
        v.push(Value::Empty);
        d.push(Value::Error(CellError::NA));
        is_err(ev("XIRR", vec![rf(col_vals(v.clone())), rf(col_vals(d.clone()))]), CellError::NA);
        is_err(ev("XNPV", vec![n(0.09), rf(col_vals(v)), rf(col_vals(d))]), CellError::NA);
    }
    for (extra_v, extra_d) in [
        (Value::Empty, Value::Number(-5.0)),
        (Value::Number(0.0), Value::Number(-5.0)),
        (Value::Number(100.0), Value::Empty),
        (Value::Number(100.0), Value::Number(0.0)),
        (Value::Number(100.0), Value::Number(1.0)),
    ] {
        let mut v = base_v();
        let mut d = base_d();
        v.push(extra_v);
        d.push(extra_d);
        is_err(ev("XIRR", vec![rf(col_vals(v.clone())), rf(col_vals(d.clone()))]), CellError::Num);
        is_err(ev("XNPV", vec![n(0.09), rf(col_vals(v)), rf(col_vals(d))]), CellError::Num);
    }

    // XIRR allows dates earlier than dates[0]; XNPV rejects them with #NUM!.
    {
        let mut v = base_v();
        let mut d = base_d();
        v.push(Value::Number(100.0));
        d.push(Value::Number(39000.0));
        close_tol(ev("XIRR", vec![rf(col_vals(v.clone())), rf(col_vals(d.clone()))]), 0.399763959646225, 1e-6);
        is_err(ev("XNPV", vec![n(0.09), rf(col_vals(v)), rf(col_vals(d))]), CellError::Num);
    }

    // First element non-numeric: XNPV returns #VALUE! (for Empty/Text/Bool in values[0] or dates[0]);
    // XIRR returns 2.9802322387695314e-09 when values[0] is 0 or Empty, and #VALUE! for text.
    for (v0, d0) in [
        (Value::Empty, Value::Number(39000.0)),
        (Value::Empty, Value::Number(39600.0)),
        (Value::Empty, Value::Empty),
        (Value::Number(0.0), Value::Empty),
    ] {
        let mut v = vec![v0];
        v.extend(base_v());
        let mut d = vec![d0];
        d.extend(base_d());
        close_tol(ev("XIRR", vec![rf(col_vals(v.clone())), rf(col_vals(d.clone()))]), 2.9802322387695314e-09, 1e-15);
        is_err(ev("XNPV", vec![n(0.09), rf(col_vals(v)), rf(col_vals(d))]), CellError::Value);
    }
    {
        let mut v = vec![Value::Number(0.0)];
        v.extend(base_v());
        let mut d = vec![Value::Number(39000.0)];
        d.extend(base_d());
        close_tol(ev("XIRR", vec![rf(col_vals(v.clone())), rf(col_vals(d.clone()))]), 2.9802322387695314e-09, 1e-15);
        close_tol(ev("XNPV", vec![n(0.09), rf(col_vals(v)), rf(col_vals(d))]), 1877.205982260039, 1e-9);
    }
    {
        let mut v = vec![Value::text("x")];
        v.extend(base_v());
        let mut d = vec![Value::Number(39000.0)];
        d.extend(base_d());
        is_err(ev("XIRR", vec![rf(col_vals(v.clone())), rf(col_vals(d.clone()))]), CellError::Value);
        is_err(ev("XNPV", vec![n(0.09), rf(col_vals(v)), rf(col_vals(d))]), CellError::Value);
    }

    // Scalar text value in XIRR returns #VALUE!, not #NUM!.
    is_err(ev("XIRR", vec![t("abc"), n(39448.0)]), CellError::Value);
}

#[test]
fn depreciation() {
    close(ev("SLN", vec![n(30000.0), n(7500.0), n(10.0)]), 2250.0);
    is_err(ev("SLN", vec![n(30000.0), n(7500.0), n(0.0)]), CellError::Div0);
    close_tol(ev("SYD", vec![n(30000.0), n(7500.0), n(10.0), n(1.0)]), 4090.909091, 1e-9);
    close_tol(ev("SYD", vec![n(30000.0), n(7500.0), n(10.0), n(10.0)]), 409.0909091, 1e-9);
    let dbv = |p: f64| ev("DB", vec![n(1000000.0), n(100000.0), n(6.0), n(p), n(7.0)]);
    close_tol(dbv(1.0), 186083.3333, 1e-9);
    close_tol(dbv(2.0), 259639.4167, 1e-9);
    close_tol(dbv(3.0), 176814.4428, 1e-9);
    close_tol(dbv(7.0), 15845.09847, 1e-9);
    is_err(dbv(8.0), CellError::Num);
    close_tol(ev("DDB", vec![n(2400.0), n(300.0), n(3650.0), n(1.0)]), 1.315068493, 1e-8);
    close(ev("DDB", vec![n(2400.0), n(300.0), n(120.0), n(1.0), n(2.0)]), 40.0);
    close(ev("DDB", vec![n(2400.0), n(300.0), n(10.0), n(1.0), n(2.0)]), 480.0);
    close_tol(ev("DDB", vec![n(2400.0), n(300.0), n(10.0), n(2.0), n(1.5)]), 306.0, 1e-12);
    close_tol(ev("DDB", vec![n(2400.0), n(300.0), n(10.0), n(10.0)]), 22.1225472, 1e-8);
    is_err(ev("DDB", vec![n(2400.0), n(300.0), n(10.0), n(11.0)]), CellError::Num);
    close_tol(ev("VDB", vec![n(2400.0), n(300.0), n(3650.0), n(0.0), n(1.0)]), 1.315068493, 1e-8);
    close(ev("VDB", vec![n(2400.0), n(300.0), n(120.0), n(0.0), n(1.0)]), 40.0);
    close(ev("VDB", vec![n(2400.0), n(300.0), n(10.0), n(0.0), n(1.0)]), 480.0);
    close_tol(ev("VDB", vec![n(2400.0), n(300.0), n(120.0), n(6.0), n(18.0)]), 396.3060533, 1e-8);
    close_tol(ev("VDB", vec![n(2400.0), n(300.0), n(120.0), n(6.0), n(18.0), n(1.5)]), 311.8089367, 1e-8);
    close(ev("VDB", vec![n(2400.0), n(300.0), n(10.0), n(0.0), n(0.875), n(1.5)]), 315.0);
    // Over the whole life the total depreciation is cost - salvage.
    close(ev("VDB", vec![n(2400.0), n(300.0), n(10.0), n(0.0), n(10.0)]), 2100.0);
    is_err(ev("VDB", vec![n(2400.0), n(300.0), n(10.0), n(5.0), n(4.0)]), CellError::Num);
    close_tol(ev("AMORLINC", vec![n(2400.0), d(2008, 8, 19), d(2008, 12, 31), n(300.0), n(1.0), n(0.15), n(1.0)]), 360.0, 1e-9);
    close(ev("AMORDEGRC", vec![n(2400.0), d(2008, 8, 19), d(2008, 12, 31), n(300.0), n(1.0), n(0.15), n(1.0)]), 776.0);
}

#[test]
fn amordegrc_rounds_the_output_without_rounding_each_prior_year() {
    // Excel's cached result in a public test workbook (period 5, 30/360 European).
    close(ev("AMORDEGRC", vec![n(12064.0), d(2008, 5, 5), d(2008, 11, 30), n(285.0), n(5.0), n(0.14), n(4.0)]), 604.0);
}

#[test]
fn coupon_day_counts_accept_zero_settlement() {
    // Excel's cached results in public test workbooks with blank settlement arguments.
    let coupon = |name, m, f| ev(name, vec![n(0.0), m, n(f), n(0.0)]);
    let maturity = d(2011, 8, 27);
    close(coupon("COUPDAYBS", maturity.clone(), 2.0), 0.0);
    close(coupon("COUPDAYS", maturity.clone(), 2.0), 180.0);
    close(coupon("COUPDAYSNC", maturity, 2.0), 57.0);
    close(coupon("COUPDAYSNC", d(2010, 10, 28), 4.0), 28.0);
    close(coupon("COUPDAYSNC", d(2011, 4, 21), 1.0), 111.0);
    // No cache covers Actual/actual here: the period from 1900 January day 0 must not exceed a year.
    close(ev("COUPDAYS", vec![n(0.0), d(2011, 8, 27), n(1.0), n(1.0)]), 366.0);
    close(ev("COUPDAYS", vec![n(0.0), d(2011, 8, 27), n(2.0), n(1.0)]), 182.0);
}

#[test]
fn coupons() {
    let args = |f: &str| ev(f, vec![d(2011, 1, 25), d(2011, 11, 15), n(2.0), n(1.0)]);
    close(args("COUPDAYBS"), 71.0);
    close(args("COUPDAYS"), 181.0);
    close(args("COUPDAYSNC"), 110.0);
    close(args("COUPNCD"), 40678.0);
    close(args("COUPPCD"), 40497.0);
    close(args("COUPNUM"), 2.0);
    close(ev("COUPDAYS", vec![d(2011, 1, 25), d(2011, 11, 15), n(2.0), n(0.0)]), 180.0);
    close(ev("COUPDAYS", vec![d(2011, 1, 25), d(2011, 11, 15), n(4.0), n(3.0)]), 91.25);
    close(ev("COUPNUM", vec![d(2007, 1, 25), d(2008, 11, 15), n(2.0), n(1.0)]), 4.0);
    is_err(ev("COUPNUM", vec![d(2012, 1, 25), d(2011, 11, 15), n(2.0)]), CellError::Num);
    is_err(ev("COUPNUM", vec![d(2011, 1, 25), d(2011, 11, 15), n(3.0)]), CellError::Num);
    is_err(ev("COUPNUM", vec![d(2011, 1, 25), d(2011, 11, 15), n(2.0), n(5.0)]), CellError::Num);
    // End-of-month maturity keeps month-end coupon dates.
    close(ev("COUPPCD", vec![d(2011, 3, 15), d(2011, 11, 30), n(2.0)]), serial_from_ymd(DateSystem::D1900, 2010, 11, 30).unwrap());
    close(ev("COUPNCD", vec![d(2011, 3, 15), d(2011, 11, 30), n(2.0)]), serial_from_ymd(DateSystem::D1900, 2011, 5, 31).unwrap());
}

#[test]
fn securities() {
    close_tol(ev("DISC", vec![d(2007, 1, 25), d(2007, 6, 15), n(97.975), n(100.0), n(1.0)]), 0.052420213, 1e-8);
    close_tol(ev("PRICEDISC", vec![d(2008, 2, 16), d(2008, 3, 1), n(0.0525), n(100.0), n(2.0)]), 99.79583333, 1e-9);
    close_tol(ev("YIELDDISC", vec![d(2008, 2, 16), d(2008, 3, 1), n(99.795), n(100.0), n(2.0)]), 0.052823, 1e-5);
    close_tol(ev("INTRATE", vec![d(2008, 2, 15), d(2008, 5, 15), n(1000000.0), n(1014420.0), n(2.0)]), 0.05768, 1e-9);
    close_tol(ev("RECEIVED", vec![d(2008, 2, 15), d(2008, 5, 15), n(1000000.0), n(0.0575), n(2.0)]), 1014584.654, 1e-9);
    is_err(ev("DISC", vec![d(2008, 2, 15), d(2008, 1, 15), n(97.0), n(100.0)]), CellError::Num);
    close_tol(ev("TBILLPRICE", vec![d(2008, 3, 31), d(2008, 6, 1), n(0.09)]), 98.45, 1e-12);
    close_tol(ev("TBILLYIELD", vec![d(2008, 3, 31), d(2008, 6, 1), n(98.45)]), 0.091417, 1e-6);
    close_tol(ev("TBILLEQ", vec![d(2008, 3, 31), d(2008, 6, 1), n(0.0914)]), 0.094151, 1e-6);
    is_err(ev("TBILLPRICE", vec![d(2008, 3, 31), d(2009, 6, 1), n(0.09)]), CellError::Num);
    close_tol(ev("ACCRINTM", vec![d(2008, 4, 1), d(2008, 6, 15), n(0.1), n(1000.0), n(3.0)]), 20.54794521, 1e-9);
    is_err(ev("ACCRINTM", vec![d(2008, 6, 15), d(2008, 4, 1), n(0.1)]), CellError::Num);
    close_tol(ev("ACCRINT", vec![d(2008, 3, 1), d(2008, 8, 31), d(2008, 5, 1), n(0.1), n(1000.0), n(2.0), n(0.0)]), 16.66666667, 1e-9);
    close_tol(ev("ACCRINT", vec![d(2008, 3, 5), d(2008, 8, 31), d(2008, 5, 1), n(0.1), n(1000.0), n(2.0), n(0.0), b(false)]), 15.55555556, 1e-9);
    close_tol(ev("PRICEMAT", vec![d(2008, 2, 15), d(2008, 4, 13), d(2007, 11, 11), n(0.061), n(0.061), n(0.0)]), 99.98449888, 1e-9);
    close_tol(ev("YIELDMAT", vec![d(2008, 3, 15), d(2008, 11, 3), d(2007, 11, 8), n(0.0625), n(100.0123), n(0.0)]), 0.060954, 1e-6);
    // Excel's cached result in a public test workbook with an empty issue date (serial zero).
    close_tol(ev("PRICEMAT", vec![d(2008, 2, 22), d(2008, 4, 13), n(0.0), n(0.13), n(0.22), n(0.0)]), 56.27135211824066, 1e-12);
    close_tol(ev("PRICE", vec![d(2008, 2, 15), d(2017, 11, 15), n(0.0575), n(0.065), n(100.0), n(2.0), n(0.0)]), 94.63436, 1e-7);
    close_tol(ev("YIELD", vec![d(2008, 2, 15), d(2016, 11, 15), n(0.0575), n(95.04287), n(100.0), n(2.0), n(0.0)]), 0.065, 1e-6);
    is_err(ev("PRICE", vec![d(2008, 2, 15), d(2017, 11, 15), n(-0.01), n(0.065), n(100.0), n(2.0)]), CellError::Num);
    close_tol(ev("DURATION", vec![d(2018, 7, 1), d(2048, 1, 1), n(0.08), n(0.09), n(2.0), n(1.0)]), 10.9191453, 1e-8);
    close_tol(ev("MDURATION", vec![d(2008, 1, 1), d(2016, 1, 1), n(0.08), n(0.09), n(2.0), n(1.0)]), 5.73567, 1e-6);
    // A one-coupon bond uses the closed form for yield; PRICE and YIELD invert each other.
    let p = ev("PRICE", vec![d(2008, 2, 15), d(2008, 6, 15), n(0.05), n(0.04), n(100.0), n(2.0)]);
    let pv = match p {
        Value::Number(x) => x,
        _ => panic!(),
    };
    close_tol(ev("YIELD", vec![d(2008, 2, 15), d(2008, 6, 15), n(0.05), n(pv), n(100.0), n(2.0)]), 0.04, 1e-9);
}

fn number(v: Value) -> f64 {
    match v {
        Value::Number(x) => x,
        other => panic!("expected a number, got {other:?}"),
    }
}

/// A negative fractional basis is #NUM!, not truncation toward zero (#4058).
#[test]
fn negative_fractional_basis_is_rejected() {
    let price = |basis: f64| ev("PRICE", vec![d(2024, 1, 15), d(2025, 6, 30), n(0.05), n(0.04), n(100.0), n(2.0), n(basis)]);
    is_err(price(-0.9), CellError::Num);
    is_err(ev("COUPDAYS", vec![d(2011, 1, 25), d(2011, 11, 15), n(2.0), n(-0.9)]), CellError::Num);
    is_err(ev("PRICEMAT", vec![d(2008, 2, 15), d(2008, 4, 13), d(2007, 11, 11), n(0.061), n(0.061), n(-0.9)]), CellError::Num);
    is_err(ev("ACCRINTM", vec![d(2008, 4, 1), d(2008, 6, 15), n(0.1), n(1000.0), n(-0.5)]), CellError::Num);
    // Controls: a positive fraction still truncates to basis 0, and -1 is still #NUM!.
    close_tol(price(0.9), 101.40114791702759, 1e-9);
    close_tol(price(0.0), 101.40114791702759, 1e-9);
    close(ev("COUPDAYS", vec![d(2011, 1, 25), d(2011, 11, 15), n(2.0), n(0.9)]), 180.0);
    is_err(price(-1.0), CellError::Num);
}

#[test]
fn odd_periods() {
    // The worked examples on Microsoft's function pages (results as printed there).
    let first = |x: f64, rest: &[f64]| {
        let mut a = vec![d(2008, 11, 11), d(2021, 3, 1), d(2008, 10, 15), d(2009, 3, 1), n(x)];
        a.extend(rest.iter().map(|v| n(*v)));
        a
    };
    close_tol(ev("ODDFPRICE", first(0.0785, &[0.0625, 100.0, 2.0, 1.0])), 113.60, 0.005 / 113.6);
    close_tol(ev("ODDFYIELD", first(0.0575, &[84.50, 100.0, 2.0, 0.0])), 0.0772, 0.00005);
    let lp = vec![d(2008, 2, 7), d(2008, 6, 15), d(2007, 10, 15), n(0.0375), n(0.0405), n(100.0), n(2.0), n(0.0)];
    close_tol(ev("ODDLPRICE", lp), 99.88, 0.005 / 99.88);
    let ly = vec![d(2008, 4, 20), d(2008, 6, 15), d(2007, 12, 24), n(0.0375), n(99.875), n(100.0), n(2.0), n(0.0)];
    close_tol(ev("ODDLYIELD", ly), 0.04519, 0.000005);

    // Yield → price → yield, for a short and a long odd first period and a long odd last period.
    for (issue, basis) in [(d(2008, 10, 15), 0.0), (d(2007, 1, 20), 1.0), (d(2008, 1, 31), 3.0)] {
        let args = |x: f64| vec![d(2008, 11, 11), d(2021, 3, 1), issue.clone(), d(2009, 3, 1), n(0.06), n(x), n(100.0), n(2.0), n(basis)];
        let p = number(ev("ODDFPRICE", args(0.05)));
        close_tol(ev("ODDFYIELD", args(p)), 0.05, 1e-9);
    }
    let last = |x: f64| vec![d(2009, 2, 1), d(2009, 12, 15), d(2008, 3, 15), n(0.04), n(x), n(100.0), n(4.0), n(1.0)];
    let p = number(ev("ODDLPRICE", last(0.07)));
    close_tol(ev("ODDLYIELD", last(p)), 0.07, 1e-9);

    // Argument checks: frequency, basis, date order, negative yield, non-positive price.
    is_err(ev("ODDFPRICE", first(0.0785, &[0.0625, 100.0, 3.0, 1.0])), CellError::Num);
    is_err(ev("ODDFPRICE", first(0.0785, &[0.0625, 100.0, 2.0, 5.0])), CellError::Num);
    is_err(ev("ODDFPRICE", first(0.0785, &[-0.01, 100.0, 2.0, 1.0])), CellError::Num);
    is_err(ev("ODDFYIELD", first(0.0575, &[0.0, 100.0, 2.0, 0.0])), CellError::Num);
    is_err(ev("ODDFPRICE", vec![d(2009, 4, 1), d(2021, 3, 1), d(2008, 10, 15), d(2009, 3, 1), n(0.07), n(0.06), n(100.0), n(2.0)]), CellError::Num);
    is_err(ev("ODDLPRICE", vec![d(2007, 10, 1), d(2008, 6, 15), d(2007, 10, 15), n(0.0375), n(0.0405), n(100.0), n(2.0)]), CellError::Num);
    is_err(ev("ODDLYIELD", vec![d(2008, 4, 20), d(2008, 6, 15), d(2007, 12, 24), n(0.0375), n(-1.0), n(100.0), n(2.0)]), CellError::Num);
    is_err(
        ev("ODDFPRICE", first(0.0785, &[0.0625, 100.0, 2.0, 1.0]).into_iter().take(4).chain([t("x"), n(0.06), n(100.0), n(2.0)]).collect()),
        CellError::Value,
    );
}

#[test]
fn odd_periods_survive_hostile_input() {
    // Quarterly quasi-periods across the whole date range, huge rates and yields: a value or
    // an error, never a panic or a hang.
    let wide = |x: f64, y: f64| vec![n(2_957_000.0), n(2_958_465.0), n(400.0), n(2_957_900.0), n(x), n(y), n(1e300), n(4.0), n(1.0)];
    for (x, y) in [(0.05, 0.05), (1e300, 1e300), (0.0, 1e-300)] {
        let _ = ev("ODDFPRICE", wide(x, y));
        let _ = ev("ODDFYIELD", wide(x, y));
    }
    // The long walk itself works: settled early in an odd first period of ~32,000 quarters,
    // a small yield round-trips.
    let long = |y: f64| vec![n(500.0), n(2_958_465.0), n(400.0), n(2_957_900.0), n(0.05), n(y), n(100.0), n(4.0), n(1.0)];
    let p = number(ev("ODDFPRICE", long(0.0001)));
    close_tol(ev("ODDFYIELD", long(p)), 0.0001, 1e-9);
    let last = |x: f64, y: f64| vec![n(2_958_000.0), n(2_958_465.0), n(400.0), n(x), n(y), n(1e300), n(4.0), n(1.0)];
    for (x, y) in [(0.05, 0.05), (1e300, 1e300), (0.0, f64::MAX)] {
        let _ = ev("ODDLPRICE", last(x, y));
        let _ = ev("ODDLYIELD", last(x, y));
    }
    is_err(ev("ODDFPRICE", vec![n(-5.0), n(1e20), n(0.0), n(1e10), n(0.05), n(0.05), n(100.0), n(2.0)]), CellError::Num);
}

#[test]
fn euroconvert() {
    // The examples on Microsoft's EUROCONVERT page.
    let ec = |x: f64, s: &str, tg: &str, rest: Vec<Arg>| {
        let mut a = vec![n(x), t(s), t(tg)];
        a.extend(rest);
        ev("EUROCONVERT", a)
    };
    close(ec(1.2, "DEM", "EUR", vec![]), 0.61);
    close(ec(1.0, "FRF", "EUR", vec![b(true), n(3.0)]), 0.152);
    close(ec(1.0, "FRF", "EUR", vec![b(false), n(3.0)]), 0.15);
    close(ec(1.0, "FRF", "DEM", vec![b(true), n(3.0)]), 0.29728616);
    // Euro to a member currency rounds to the target's calculation precision (lira: 0).
    close(ec(10.0, "eur", "ITL", vec![]), 19363.0);
    close(ec(100.0, "EUR", "IEP", vec![b(true)]), 78.7564);
    // Same currency returns the number untouched.
    close(ec(1.23456, "DEM", "DEM", vec![]), 1.23456);
    // Unknown codes and a triangulation precision below 3 are #VALUE!.
    is_err(ec(1.0, "USD", "EUR", vec![]), CellError::Value);
    is_err(ec(1.0, "FRF", "DEM", vec![b(true), n(2.0)]), CellError::Value);
    // Hostile magnitudes give a number or #NUM!, never a panic.
    is_err(ec(f64::MAX, "EUR", "ITL", vec![]), CellError::Num);
    close(ec(1.0, "FRF", "DEM", vec![b(true), n(1e300)]), 1.95583 / 6.55957);
}

#[test]
fn lifting() {
    let v = ev("SLN", vec![av(row(&[100.0, 200.0])), n(0.0), n(10.0)]);
    assert_eq!(rows_of(&v), vec![vec![nv(10.0), nv(20.0)]]);
    is_err(ev("PMT", vec![t("abc"), n(1.0), n(1.0)]), CellError::Value);
    is_err(ev("PMT", vec![e(CellError::NA), n(1.0), n(1.0)]), CellError::NA);
}

#[test]
fn securities_read_dates_in_the_1904_system() {
    let d4 = |y, m, dd| n(serial_from_ymd(DateSystem::D1904, y, m, dd).unwrap());
    let ev4 = |name: &str, args: Vec<Arg>| {
        let mut ctx = TestCtx { sys: DateSystem::D1904, ..TestCtx::default() };
        crate::call(crate::lookup(name).unwrap(), &args, &mut ctx)
    };
    let (s, m) = (d4(2011, 3, 15), d4(2011, 11, 30));
    close(ev4("COUPNCD", vec![s.clone(), m.clone(), n(2.0)]), 39232.0);
    close(ev4("COUPPCD", vec![s.clone(), m.clone(), n(4.0), n(0.0)]), 39140.0);
    close(ev4("COUPDAYBS", vec![s.clone(), m.clone(), n(4.0), n(0.0)]), 15.0);
    let accrint = vec![d4(2008, 3, 1), d4(2008, 8, 31), d4(2008, 5, 1), n(0.1), n(1000.0), n(2.0), n(1.0)];
    close_tol(ev4("ACCRINT", accrint), 16.576086956522, 1e-9);
    // Results that already matched Excel keep matching.
    let semi = |name| ev4(name, vec![s.clone(), m.clone(), n(2.0), n(0.0)]);
    close(semi("COUPPCD"), 39050.0);
    close(semi("COUPDAYS"), 180.0);
    close(semi("COUPDAYBS"), 105.0);
    close(semi("COUPDAYSNC"), 75.0);
    close(semi("COUPNUM"), 2.0);
    let price = vec![s.clone(), m.clone(), n(0.0575), n(0.065), n(100.0), n(2.0), n(0.0)];
    close_tol(ev4("PRICE", price), 99.47768286339101, 1e-9);
    close_tol(ev4("DURATION", vec![s, m, n(0.08), n(0.09), n(2.0), n(0.0)]), 0.6890136809022, 1e-9);
    let odd = vec![d4(2008, 11, 11), d4(2021, 3, 1), d4(2008, 10, 15), d4(2009, 3, 1), n(0.0785), n(0.0625), n(100.0), n(2.0), n(1.0)];
    close_tol(ev4("ODDFPRICE", odd), 113.597717474079, 1e-9);
}

/// Excel truncates ACCRINTM's dates to whole days and accrues nothing when issue equals
/// settlement, in every basis and both date systems; only issue after settlement is #NUM! (#4096).
#[test]
fn accrintm_equal_dates_accrue_zero() {
    let day = serial_from_ymd(DateSystem::D1900, 2025, 1, 15).unwrap();
    for basis in 0..=4 {
        close(ev("ACCRINTM", vec![n(day), n(day), n(0.05), n(1000.0), n(f64::from(basis))]), 0.0);
    }
    // Distinct times on the same day truncate to equal dates.
    close(ev("ACCRINTM", vec![n(day + 0.1), n(day + 0.9), n(0.05), n(1000.0), n(2.0)]), 0.0);
    close_tol(ev("ACCRINTM", vec![n(day), n(day + 1.0), n(0.05), n(1000.0), n(2.0)]), 0.1388888888888889, 1e-15);
    is_err(ev("ACCRINTM", vec![n(day + 1.0), n(day), n(0.05), n(1000.0), n(2.0)]), CellError::Num);
    // Equal dates do not excuse a zero rate or par, or an invalid basis.
    is_err(ev("ACCRINTM", vec![n(day), n(day), n(0.0), n(1000.0), n(2.0)]), CellError::Num);
    is_err(ev("ACCRINTM", vec![n(day), n(day), n(0.05), n(0.0), n(2.0)]), CellError::Num);
    is_err(ev("ACCRINTM", vec![n(day), n(day), n(0.05), n(1000.0), n(5.0)]), CellError::Num);

    let day4 = serial_from_ymd(DateSystem::D1904, 2025, 1, 15).unwrap();
    for basis in 0..=4 {
        let mut ctx = TestCtx { sys: DateSystem::D1904, ..TestCtx::default() };
        let args = vec![n(day4), n(day4), n(0.05), n(1000.0), n(f64::from(basis))];
        close(crate::call(crate::lookup("ACCRINTM").unwrap(), &args, &mut ctx), 0.0);
    }
}

type Ymd = (i64, i64, i64);

/// ACCRINT(issue, first_interest, settlement, rate, par, frequency, basis, calc_method).
fn accrint([issue, first, settle]: [Ymd; 3], [rate, par, freq, basis]: [f64; 4], calc_method: bool) -> Value {
    let day = |(y, m, dd): Ymd| d(y, m, dd);
    ev("ACCRINT", vec![day(issue), day(first), day(settle), n(rate), n(par), n(freq), n(basis), b(calc_method)])
}

/// Excel's cached ACCRINT results in a public test workbook. Whole coupon periods between issue
/// and the coupon before first_interest count one period each, settlement is measured from that
/// coupon (so it can be negative), and calc_method FALSE drops those whole periods.
#[test]
fn accrint_follows_excels_cached_results() {
    let first = (2021, 12, 1);
    // Issue on a coupon date two periods before first_interest, settlement in the earlier one.
    let dates = [(2020, 12, 1), first, (2021, 3, 1)];
    close(accrint(dates, [0.075, 100.0, 2.0, 0.0], true), 1.875);
    close(accrint(dates, [0.075, 100.0, 2.0, 0.0], false), -1.875);
    close(accrint(dates, [0.075, 100.0, 2.0, 1.0], true), 1.8647540983606556);
    close(accrint(dates, [0.075, 100.0, 2.0, 2.0], true), 1.8333333333333335);
    close(accrint(dates, [0.075, 100.0, 2.0, 2.0], false), -1.9166666666666665);
    // Issue inside a period: its stub counts over that period's own length; FALSE equals TRUE.
    let dates = [(2020, 12, 26), first, (2021, 3, 1)];
    close(accrint(dates, [0.025, 5000.0, 2.0, 0.0], false), 22.569444444444446);
    close(accrint(dates, [0.025, 5000.0, 2.0, 1.0], true), 22.494070137512765);
    // Settlement after first_interest: TRUE counts regular periods, FALSE is linear from the coupon.
    let dates = [(2021, 6, 1), first, (2022, 3, 1)];
    close(accrint(dates, [0.025, 5000.0, 2.0, 2.0], true), 93.75);
    close(accrint(dates, [0.025, 5000.0, 2.0, 2.0], false), 94.79166666666666);
    close(accrint(dates, [0.025, 5000.0, 2.0, 1.0], true), 93.23770491803279);
    close(accrint([(2021, 6, 1), first, (2022, 9, 1)], [0.075, 100.0, 2.0, 1.0], true), 9.385245901639344);
    // Settlement on a coupon date after first_interest counts that period by its days.
    close(accrint([(2020, 1, 1), (2020, 7, 1), (2021, 1, 1)], [0.025, 5000.0, 2.0, 1.0], true), 125.68681318681318);
    // Quarterly, issue off a coupon date seven quarters back.
    let dates = [(2020, 2, 3), first, (2021, 4, 12)];
    close(accrint(dates, [0.1, 1000.0, 4.0, 0.0], true), 119.16666666666667);
    close(accrint(dates, [0.1, 1000.0, 4.0, 0.0], false), -30.833333333333336);
    close(accrint(dates, [0.1, 1000.0, 4.0, 1.0], true), 118.4065934065934);
}

/// Excel's cached odd-period prices in a public test workbook: a whole quasi-coupon period of
/// ODDFPRICE's odd first period counts 1 under Actual/360, and ODDLPRICE measures its quasi-coupon
/// periods in actual days under Actual/360 and Actual/365.
#[test]
fn odd_period_prices_follow_excels_cached_results() {
    let first = |rate: f64, yld: f64, freq: f64, basis: f64| {
        ev("ODDFPRICE", vec![d(2020, 3, 1), d(2030, 3, 1), d(2020, 1, 15), d(2021, 3, 1), n(rate), n(yld), n(120.0), n(freq), n(basis)])
    };
    close(first(0.075, 0.067, 1.0, 2.0), 115.98854775223758);
    close(first(0.075, 0.067, 2.0, 2.0), 115.84574814124899);
    close(first(0.08, 0.06, 2.0, 3.0), 125.74920319203889);
    let last = |rate: f64, yld: f64, freq: f64, basis: f64| {
        ev("ODDLPRICE", vec![d(2020, 3, 1), d(2030, 3, 1), d(2020, 1, 15), n(rate), n(yld), n(120.0), n(freq), n(basis)])
    };
    close(last(0.075, 0.0589, 2.0, 2.0), 122.36705839417525);
    close(last(0.08, 0.0711, 2.0, 3.0), 116.47102012136368);
    close(last(0.075, 0.0589, 1.0, 2.0), 122.3689285685928);
    close(last(0.08, 0.0711, 1.0, 3.0), 116.47338382128387);
    // Unchanged under the other bases.
    close(last(0.075, 0.06, 2.0, 1.0), 121.51937811334447);
    close(last(0.075, 0.02, 2.0, 4.0), 162.34027777777777);
}

/// Excel's cached results in public test workbooks for discount and T-bill functions.
#[test]
fn discount_securities_follow_excels_cached_results() {
    // Actual/actual over seven years divides by YEARFRAC's average year, 365.25 here.
    close(ev("DISC", vec![n(46170.0), n(48728.0), n(12.5), n(123.0), n(1.0)]), 0.1282764259425237);
    // Within one leap year it is still 366.
    close(ev("DISC", vec![n(39472.0), n(39614.0), n(97.975), n(100.0), n(1.0)]), 0.05219366197183125);
    // A 366-day T-bill is one year for TBILLEQ; 365 days is unchanged.
    close(ev("TBILLEQ", vec![d(1940, 1, 30), d(1941, 1, 30), n(0.5)]), 0.8522961312491701);
    close(ev("TBILLEQ", vec![d(1940, 1, 30), d(1941, 1, 29), n(0.5)]), 0.8482759796652481);
}

/// Excel's cached PRICE results in public test workbooks: DSC is E - A, which differs from the
/// days to the next coupon under Actual/360 and Actual/365.
#[test]
fn price_takes_dsc_as_e_minus_a() {
    let price =
        |s: Arg, m: Arg, rate: f64, yld: f64, red: f64, freq: f64, basis: f64| ev("PRICE", vec![s, m, n(rate), n(yld), n(red), n(freq), n(basis)]);
    let (s, m) = (|| d(2020, 3, 1), || d(2030, 3, 1));
    close(price(s(), m(), 0.04, 0.05, 155.0, 1.0, 2.0), 126.04349401555694);
    close(price(s(), m(), 0.04, 0.05, 155.0, 2.0, 2.0), 125.77032071441235);
    close(price(s(), m(), 0.06, 0.07, 23.0, 2.0, 3.0), 54.196225247785335);
    close(price(s(), m(), 0.06, 0.07, 23.0, 1.0, 3.0), 53.83352296469412);
    close(price(d(2025, 4, 1), d(2028, 3, 13), 0.22, 0.12, 15.0, 1.0, 2.0), 62.736929069290866);
    // Actual/actual keeps the actual coupon period, 182 days here (not COUPDAYS's 184).
    close(price(d(2024, 1, 15), d(2026, 8, 31), 0.05, 0.06, 100.0, 2.0, 1.0), 97.59856272392635);
    // Multi-coupon YIELD inverts the empirically observed PRICE terms.
    close(ev("YIELD", vec![d(2025, 4, 1), d(2028, 3, 13), n(0.22), n(62.736929069290866), n(15.0), n(1.0), n(2.0)]), 0.12);
    // Preserve the separate timing conventions where the PRICE caches do not constrain them.
    // The single payment is 366 actual days away; E = 360. With coupon = 0, DURATION is its time.
    let bond = || vec![d(2020, 1, 1), d(2021, 1, 1), n(0.0), n(0.05), n(1.0), n(2.0)];
    close(ev("DURATION", bond()), 366.0 / 360.0);
    close(ev("MDURATION", bond()), 366.0 / 360.0 / 1.05);
    close(ev("YIELD", vec![d(2020, 1, 1), d(2021, 1, 1), n(0.0), n(95.0), n(100.0), n(1.0), n(2.0)]), (1.0 - 0.95) / 0.95 * 360.0 / 366.0);
}

/// Public Excel 2000 workbook, cached value: multi-coupon MDURATION under Actual/360 times the
/// first coupon as (E - A)/E, like multi-coupon PRICE. The actual 181 days to the next coupon
/// would give 4.950152142774259.
#[test]
fn multi_coupon_duration_uses_e_minus_a() {
    let args = |basis: f64| vec![d(1999, 1, 1), d(2007, 1, 1), n(0.18), n(0.09), n(2.0), n(basis)];
    close(ev("MDURATION", args(2.0)), 4.94749398222136);
    // Inferred for Actual/365: A = 0 on a coupon date, so E - A = E and basis 3 gives the same.
    close(ev("MDURATION", args(3.0)), 4.94749398222136);
    let Value::Number(dur) = ev("DURATION", args(2.0)) else { panic!("DURATION") };
    close(Value::Number(dur / 1.045), 4.94749398222136);
}

#[test]
fn single_coupon_price_uses_documented_dsr() {
    // Microsoft's single-coupon PRICE equation defines DSR = E - A. On the previous coupon
    // date A = 0, so DSR/E = 1 even though a leap-year period has 366 actual days.
    for basis in [2.0, 3.0] {
        close(ev("PRICE", vec![d(2020, 1, 1), d(2021, 1, 1), n(0.0), n(0.05), n(100.0), n(1.0), n(basis)]), 100.0 / 1.05);
    }
    // Mid-period, every term of the published equation: T1 = 100·rate/f + redemption,
    // T2 = yld/f·DSR/E + 1, T3 = 100·rate/f·A/E. Settlement is 9 actual days after the 2020-03-01
    // coupon; the 175 actual days to the 2020-09-01 redemption differ from DSR = E - A.
    for (basis, e) in [(2.0, 180.0), (3.0, 182.5)] {
        let (a, rate, yld, red, f) = (9.0, 0.04, 0.07, 100.0, 2.0);
        let (t1, t2, t3) = (100.0 * rate / f + red, yld / f * (e - a) / e + 1.0, 100.0 * rate / f * a / e);
        close(ev("PRICE", vec![d(2020, 3, 10), d(2020, 9, 1), n(rate), n(yld), n(red), n(f), n(basis)]), t1 / t2 - t3);
    }
}

/// Excel's cached COUPDAYS results in public test workbooks: under Actual/actual the period runs
/// from the previous coupon date to that date plus 12/frequency months by DATE arithmetic.
#[test]
fn coupdays_actual_actual_follows_excel() {
    let days = |s: Arg, m: Arg, basis: f64| ev("COUPDAYS", vec![s, m, n(2.0), n(basis)]);
    close(days(d(2024, 4, 1), d(2026, 8, 31), 1.0), 182.0);
    close(days(d(2024, 1, 15), d(2026, 8, 30), 1.0), 184.0);
    close(days(d(2020, 1, 1), d(2021, 1, 1), 1.0), 182.0);
    // The other bases, and the coupon dates themselves, are unchanged.
    close(days(d(2024, 1, 15), d(2026, 8, 30), 0.0), 180.0);
    close(days(d(2024, 1, 15), d(2026, 8, 30), 3.0), 182.5);
    close(ev("COUPDAYSNC", vec![d(2024, 1, 15), d(2026, 8, 30), n(2.0), n(1.0)]), 45.0);
    close(ev("COUPPCD", vec![d(2024, 1, 15), d(2026, 8, 30), n(2.0), n(0.0)]), 45168.0);
}

/// Excel's cached CUMIPMT/CUMPRINC, IPMT/PPMT, FV and XNPV results in public test workbooks.
#[test]
fn cash_flow_functions_follow_excels_cached_results() {
    let cum = |f: &str, np: f64, start: f64, end: f64| ev(f, vec![n(0.01), n(np), n(8000.0), n(start), n(end), n(1.0)]);
    // The whole periods inside [start, end]: 1.2..8.53 is periods 2 to 8.
    close(cum("CUMIPMT", 36.0, 1.2, 8.53), -501.92756475693704);
    close(cum("CUMPRINC", 36.0, 1.2, 8.53), -1339.6579298169904);
    is_err(cum("CUMPRINC", 36.0, 5.1, 5.0), CellError::Num);
    // A fractional nper is kept, not truncated.
    let frac = |f: &str| ev(f, vec![n(0.1), n(29.9), n(8000.0), n(3.0), n(10.0), n(1.0)]);
    close(frac("CUMIPMT"), -5557.470043410287);
    close(frac("CUMPRINC"), -618.008757727844);
    // IPMT and PPMT take a period up to, not including, nper + 1.
    let per = |f: &str, p: f64| ev(f, vec![n(0.1), n(p), n(3.0), n(8000.0), n(10.0), n(1.0)]);
    close(per("IPMT", 3.9), -26.866364667656377);
    close(per("PPMT", 3.9), -2900.351432640776);
    is_err(per("IPMT", 4.0), CellError::Num);
    is_err(per("PPMT", 4.0), CellError::Num);
    // At 2^53, adding one to nper rounds back to nper, but per == nper is still valid.
    let huge = 2.0_f64.powi(53);
    close(ev("IPMT", vec![n(0.0), n(huge), n(huge), n(100.0)]), 0.0);
    // (1 + rate)^nper divides by zero at -100% over negative periods.
    is_err(ev("FV", vec![n(-1.0), n(-2.0), n(1.0)]), CellError::Div0);
    is_err(ev("FV", vec![n(-3.0), n(-3.5), n(1.0)]), CellError::Num);
    // XNPV refuses a negative rate.
    let flows = rf(col(&[-100.0, 23.0, 30.0, 10.0, 20.0, 5.0]));
    let dates = rf(col(&[44958.0, 44986.0, 45017.0, 45078.0, 45108.0, 45139.0]));
    is_err(ev("XNPV", vec![n(-0.3), flows.clone(), dates.clone()]), CellError::Num);
    assert!(matches!(ev("XNPV", vec![n(0.1), flows, dates]), Value::Number(_)));
}

#[test]
fn cumulative_period_bounds_reject_nan_nper() {
    // Construct a raw Number to bypass Value::number's normal conversion to #NUM!.
    let args = |np, start, end| vec![n(0.01), Arg::val(Value::Number(np)), n(8000.0), n(start), n(end), n(1.0)];
    // Reject enormous period numbers before a loop can get stuck at IEEE-754's 2^53.
    let huge = 2.0_f64.powi(53);
    assert_eq!(crate::financial::cumulative_args(&args(f64::NAN, huge, huge)), Err(CellError::Num));
    is_err(ev("CUMIPMT", args(f64::NAN, 1.0, 1.0)), CellError::Num);
    // An empty integer interval has no loop and no work to charge for it.
    close(ev("CUMIPMT", args(36.0, 1.1, 1.9)), 0.0);
}

/// Excel's cached results in public test workbooks: a TRUE or FALSE argument cell is #VALUE! for
/// these functions, where the core functions (FV, PMT...) read it as 1 or 0.
#[test]
fn analysis_functions_refuse_logical_cells() {
    let t_ = || rf(Value::Bool(true));
    is_err(ev("CUMIPMT", vec![n(0.01), n(36.0), n(8000.0), t_(), n(10.0), n(0.0)]), CellError::Value);
    is_err(ev("CUMPRINC", vec![n(0.0083), n(36.0), n(8000.0), n(3.0), n(10.0), t_()]), CellError::Value);
    is_err(ev("EFFECT", vec![n(10.0), t_()]), CellError::Value);
    is_err(ev("NOMINAL", vec![rf(Value::Bool(false)), n(2.9)]), CellError::Value);
    is_err(ev("DOLLARDE", vec![t_(), n(2.0)]), CellError::Value);
    is_err(ev("DOLLARFR", vec![n(2.0), t_()]), CellError::Value);
    is_err(ev("TBILLPRICE", vec![t_(), n(45731.0), n(0.5)]), CellError::Value);
    is_err(ev("TBILLEQ", vec![n(45366.0), n(45731.0), t_()]), CellError::Value);
    is_err(ev("TBILLYIELD", vec![t_(), n(45731.0), n(2000.0)]), CellError::Value);
    // Numeric text still reads as a number, and FV still reads TRUE as type 1.
    close(ev("TBILLPRICE", vec![rf(tv("45366")), rf(tv("45731")), rf(tv("0.5"))]), 49.30555555555556);
    close(ev("FV", vec![n(-0.9), n(3.0), n(100.0), n(300.0), t_()]), -11.399999999999995);
}
