//! ECMA-376 Part 1 §20.1.2.3. Preserve unresolved system/placeholder colours as markup rather
//! than guessing an operating-system palette or an inherited style.

use gridcraft_engine::model::Theme;

use super::{
    drawing_vocab::PRESET_COLORS,
    drawing_xml::{DML, Node, pct},
};

fn gamma(v: f64) -> f64 {
    if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

fn inverse_gamma(v: f64) -> f64 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn unit(v: f64) -> f64 {
    v.clamp(0., 1.)
}
fn angle(v: &str) -> Option<f64> {
    Some(v.parse::<i32>().ok()? as f64 / 21_600_000.)
}

fn rgb(v: u32) -> [f64; 3] {
    [v >> 16, (v >> 8) & 255, v & 255].map(|v| v as f64 / 255.)
}

fn hsl([r, g, b]: [f64; 3]) -> [f64; 3] {
    let hi = r.max(g).max(b);
    let lo = r.min(g).min(b);
    let d = hi - lo;
    let l = (hi + lo) * 0.5;
    if d == 0. {
        return [0., 0., l];
    }
    let h = if hi == r {
        (g - b) / d
    } else if hi == g {
        (b - r) / d + 2.
    } else {
        (r - g) / d + 4.
    };
    [(h / 6.).rem_euclid(1.), d / (1. - (2. * l - 1.).abs()), l]
}

fn from_hsl([h, s, l]: [f64; 3]) -> [f64; 3] {
    let a = s * l.min(1. - l);
    [0., 8., 4.].map(|n| {
        let k = (n + 12. * h).rem_euclid(12.);
        l - a * (k - 3.).min(9. - k).clamp(-1., 1.)
    })
}

fn scheme(value: &str, theme: &Theme) -> Option<u32> {
    let index = match value {
        "lt1" | "bg1" => 0,
        "dk1" | "tx1" => 1,
        "lt2" | "bg2" => 2,
        "dk2" | "tx2" => 3,
        "accent1" => 4,
        "accent2" => 5,
        "accent3" => 6,
        "accent4" => 7,
        "accent5" => 8,
        "accent6" => 9,
        "hlink" => 10,
        "folHlink" => 11,
        _ => return None,
    };
    theme.colors.get(index).copied()
}

fn hex(v: &str) -> Option<u32> {
    (v.len() == 6).then(|| u32::from_str_radix(v, 16).ok()).flatten()
}

/// Transform in markup order, preserving an HSL representation across successive HSL operations
/// (in particular, hue is meaningful even when the current luminance is zero).
pub(super) fn resolve(c: &Node, theme: &Theme) -> Option<([u8; 3], u32)> {
    if c.ns != DML {
        return None;
    }
    let val = || c.a("val");
    let p = |k| pct(c.a(k)?);
    let mut h = None;
    let mut srgb = match c.name.as_str() {
        "srgbClr" => rgb(hex(val()?)?),
        "scrgbClr" => [p("r")?, p("g")?, p("b")?].map(|v| gamma(unit(v))),
        "hslClr" => {
            let start = [angle(c.a("hue")?)?.rem_euclid(1.), unit(p("sat")?), unit(p("lum")?)];
            h = Some(start);
            from_hsl(start)
        }
        "schemeClr" => rgb(scheme(val()?, theme)?),
        "sysClr" => rgb(hex(c.a("lastClr")?)?),
        "prstClr" => {
            let v = val()?;
            let i = PRESET_COLORS.binary_search_by_key(&v, |&(n, _)| n).ok()?;
            rgb(PRESET_COLORS[i].1)
        }
        _ => return None,
    };
    let mut alpha = 1.;
    for t in &c.kids {
        if t.ns != DML || !t.kids.is_empty() {
            return None;
        }
        let val = || t.a("val");
        let p = || pct(val()?);
        let key = t.name.as_str();
        if let Some(k) = ["alpha", "hue", "sat", "lum", "red", "green", "blue"].into_iter().find(|k| key.starts_with(k)) {
            let op = key.strip_prefix(k)?;
            let is_hsl = matches!(k, "hue" | "sat" | "lum");
            let value = if k == "hue" && op != "Mod" { angle(val()?)? } else { p()? };
            let edit = |v: f64| match op {
                "" => Some(value),
                "Off" => Some(v + value),
                "Mod" => Some(v * value),
                _ => None,
            };
            if is_hsl {
                let triplet = h.get_or_insert_with(|| hsl(srgb));
                let i = match k {
                    "hue" => 0,
                    "sat" => 1,
                    _ => 2,
                };
                let v = edit(triplet[i])?;
                triplet[i] = if i == 0 { v.rem_euclid(1.) } else { unit(v) };
                srgb = from_hsl(*triplet);
            } else if k == "alpha" {
                alpha = unit(edit(alpha)?);
            } else {
                let i = match k {
                    "red" => 0,
                    "green" => 1,
                    _ => 2,
                };
                srgb[i] = unit(edit(srgb[i])?);
                h = None;
            }
        } else {
            srgb = match key {
                "tint" => {
                    let f = unit(p()?);
                    srgb.map(|v| gamma(inverse_gamma(unit(v)) * f + 1. - f))
                }
                "shade" => {
                    let f = unit(p()?);
                    srgb.map(|v| gamma(inverse_gamma(unit(v)) * f))
                }
                "comp" => {
                    let [h, s, l] = h.unwrap_or_else(|| hsl(srgb));
                    from_hsl([(h + 0.5).rem_euclid(1.), s, l])
                }
                "inv" => srgb.map(|v| 1. - v),
                // The standard does not prescribe weights for the relative primaries. Do not
                // collapse a gray transform into an explicit RGB using implementation weights.
                "gray" => return None,
                "gamma" => srgb.map(|v| gamma(unit(v))),
                "invGamma" => srgb.map(|v| inverse_gamma(unit(v))),
                _ => return None,
            };
            h = None;
        }
    }
    Some((srgb.map(|v| (unit(v) * 255.).round() as u8), (alpha * 100_000.).round() as u32))
}
