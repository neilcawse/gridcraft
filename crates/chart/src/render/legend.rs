use super::frame::Bx;
use super::trend::supports_trendline;
use super::{
    Chart, ChartData, ChartKind, Ctx, DOWN, HAlign, LABEL_SIZE, MAX_CATS, MAX_SERIES, MAX_TRENDLINES, Prim, Rgba, TEXT, Theme, UP, VAlign, auto_name,
    series_color,
};
use gridcraft_model::LegendPos;

/// How a legend entry's swatch is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Swatch {
    Box,
    Line,
    LineMarker,
    Marker,
}

/// Category palette colour of point `j` (ignoring any series' `<c:dPt>` overrides).
pub(super) fn category_color(data: &ChartData, j: usize) -> Rgba {
    match (j, data.series.first()) {
        (0, Some(s)) => s.color,
        _ => j.checked_rem(data.palette.len()).and_then(|k| data.palette.get(k)).copied().unwrap_or_else(|| series_color(&Theme::default(), j)),
    }
}

/// Colour of point `j` for charts that colour by point (pie, doughnut, treemap, sunburst).
/// Returns transparent `[0, 0, 0, 0]` when the point explicitly has `no_fill`.
pub(super) fn point_color(data: &ChartData, j: usize) -> Rgba {
    if let Some(pt) = data.series.first().and_then(|s| s.point_style(j)) {
        if pt.no_fill {
            return [0, 0, 0, 0];
        }
        if let Some(fill) = pt.fill {
            return fill;
        }
    }
    category_color(data, j)
}

/// Outline colour of point `j` for pie/doughnut legend swatches, when explicitly styled.
pub(super) fn point_swatch_stroke(data: &ChartData, j: usize) -> Option<Rgba> {
    let s = data.series.first()?;
    if let Some(pt) = s.point_style(j) {
        if pt.no_line {
            return None;
        }
        if let Some((c, _)) = pt.stroke {
            return Some(c);
        }
    }
    if s.no_line { None } else { s.line.map(|(c, _)| c) }
}
fn first_len(data: &ChartData) -> usize {
    data.series.first().map(|s| s.values.len()).unwrap_or(0)
}

pub(super) fn cat_label(data: &ChartData, j: usize) -> String {
    data.categories.get(j).cloned().unwrap_or_else(|| (j + 1).to_string())
}

/// Styled legend entry: `(label, fill_or_line_color, optional_box_outline, swatch_kind)`.
pub(super) type StyledEntry = (String, Rgba, Option<Rgba>, Swatch);

/// Whether a single-series bar/column chart colours its points individually (via `<c:dPt>` fills
/// or `<c:varyColors val="1"/>`), so Excel shows one legend entry per category rather than one
/// series swatch.
fn single_series_varied_points(data: &ChartData) -> bool {
    if data.series.len() != 1 {
        return false;
    }
    let Some(s) = data.series.first() else { return false };
    if !matches!(
        s.kind,
        ChartKind::ColumnClustered
            | ChartKind::ColumnStacked
            | ChartKind::ColumnStacked100
            | ChartKind::BarClustered
            | ChartKind::BarStacked
            | ChartKind::BarStacked100
    ) {
        return false;
    }
    let n = s.values.len().min(MAX_CATS);
    if n < 2 || s.points.is_empty() {
        return false;
    }
    let mut first: Option<Rgba> = None;
    let mut varied = false;
    for j in 0..n {
        let Some(fill) = s.point_style(j).filter(|p| !p.no_fill).and_then(|p| p.fill) else {
            return false;
        };
        match first {
            None => first = Some(fill),
            Some(f) if f != fill => varied = true,
            _ => {}
        }
    }
    varied
}

/// The cumulative line's colour: the second palette colour, so it stands apart from the bars.
pub(super) fn pareto_line_color(data: &ChartData) -> Rgba {
    data.palette.get(1).copied().or_else(|| data.series.first().map(|_| series_color(&Theme::default(), 1))).unwrap_or(TEXT)
}

/// Interface strings a chart legend can need. The UI passes translated text; the default is
/// English for callers without an interface language (PDF export, tests).
#[derive(Clone, Copy, Debug)]
pub struct ChartLabels<'a> {
    /// Legend name of a Pareto chart's cumulative line.
    pub cumulative: &'a str,
}

impl Default for ChartLabels<'_> {
    fn default() -> Self {
        Self { cumulative: "Cumulative %" }
    }
}

/// Legend entries with optional swatch outline colours (used internally by `draw_legend`).
pub(super) fn legend_entries_styled(chart: &Chart, data: &ChartData, labels: &ChartLabels<'_>) -> Vec<StyledEntry> {
    if chart.legend == LegendPos::None {
        return vec![];
    }
    match chart.kind {
        // Pie, doughnut (Excel's default `varyColors=1`, so every ring repeats the category colours
        // and the legend names categories rather than series), treemap and sunburst.
        ChartKind::Pie | ChartKind::Doughnut | ChartKind::Treemap | ChartKind::Sunburst => {
            let n = first_len(data).min(MAX_CATS);
            (0..n).map(|j| (cat_label(data, j), point_color(data, j), point_swatch_stroke(data, j), Swatch::Box)).collect()
        }
        ChartKind::Histogram | ChartKind::Funnel | ChartKind::Stock => vec![],
        ChartKind::Pareto => match data.series.first() {
            Some(s) => {
                vec![(s.name.clone(), s.color, None, Swatch::Box), (labels.cumulative.to_string(), pareto_line_color(data), None, Swatch::Line)]
            }
            None => vec![],
        },
        ChartKind::Waterfall => {
            if data.series.is_empty() {
                return vec![];
            }
            let total = data.series.first().map(|s| s.color).unwrap_or(TEXT);
            vec![("Increase".into(), UP, None, Swatch::Box), ("Decrease".into(), DOWN, None, Swatch::Box), ("Total".into(), total, None, Swatch::Box)]
        }
        _ if single_series_varied_points(data) => {
            let n = first_len(data).min(MAX_CATS);
            (0..n).map(|j| (cat_label(data, j), point_color(data, j), point_swatch_stroke(data, j), Swatch::Box)).collect()
        }
        _ => {
            let series = data.series.iter().take(MAX_SERIES);
            let mut out: Vec<StyledEntry> = series
                .clone()
                .map(|s| {
                    let sw = match s.kind {
                        ChartKind::Line | ChartKind::LineStacked | ChartKind::LineStacked100 | ChartKind::Radar | ChartKind::ScatterLines => {
                            Swatch::Line
                        }
                        ChartKind::LineMarkers | ChartKind::LineStacked100Markers => Swatch::LineMarker,
                        ChartKind::Scatter | ChartKind::Bubble => Swatch::Marker,
                        _ => Swatch::Box,
                    };
                    let stroke = if sw == Swatch::Box && !s.no_line { s.line.map(|(c, _)| c) } else { None };
                    (s.name.clone(), s.color, stroke, sw)
                })
                .collect();
            // Trendlines follow the series, named "Linear (Sales)" unless given a name.
            for s in series.filter(|s| supports_trendline(s.kind)) {
                for t in s.trendlines.iter().take(MAX_TRENDLINES) {
                    out.push((t.spec.name.clone().unwrap_or_else(|| auto_name(t.spec.kind, &s.name)), t.color, None, Swatch::Line));
                }
            }
            out
        }
    }
}

/// Legend entries (text, colour, swatch) `render` draws for this chart; empty when hidden.
pub fn legend_entries(chart: &Chart, data: &ChartData) -> Vec<(String, Rgba, Swatch)> {
    legend_entries_with(chart, data, &ChartLabels::default())
}

/// [`legend_entries`] with interface strings supplied by the UI.
pub fn legend_entries_with(chart: &Chart, data: &ChartData, labels: &ChartLabels<'_>) -> Vec<(String, Rgba, Swatch)> {
    legend_entries_styled(chart, data, labels).into_iter().map(|(t, c, _, sw)| (t, c, sw)).collect()
}

// ---------------------------------------------------------------- legend

pub(super) fn swatch_w(sw: Swatch, s: f32) -> f32 {
    if sw == Swatch::Box { s } else { s * 2.0 }
}

pub(super) fn draw_swatch(ctx: &mut Ctx, sw: Swatch, x: f32, yc: f32, s: f32, color: Rgba, outline: Option<Rgba>) {
    match sw {
        Swatch::Box => ctx.out.push(Prim::Rect {
            x,
            y: yc - s / 2.0,
            w: s,
            h: s,
            fill: (color[3] > 0).then_some(color),
            stroke: outline.map(|c| (c, 1.0)),
            radius: 0.0,
        }),
        Swatch::Line => ctx.hline(x, x + 2.0 * s, yc, color, 2.0),
        Swatch::LineMarker => {
            ctx.hline(x, x + 2.0 * s, yc, color, 2.0);
            ctx.out.push(Prim::Circle { cx: x + s, cy: yc, r: s * 0.35, fill: Some(color), stroke: None });
        }
        Swatch::Marker => ctx.out.push(Prim::Circle { cx: x + s, cy: yc, r: s * 0.4, fill: Some(color), stroke: None }),
    }
}

pub(super) fn draw_legend(ctx: &mut Ctx, entries: &[StyledEntry], pos: LegendPos, area: Bx) -> Bx {
    let size = LABEL_SIZE;
    let row_h = size * 1.6;
    let s = size * 0.8;
    let gap = 4.0;
    let spacing = size * 1.3;
    let item_w = |ctx: &Ctx, e: &StyledEntry| swatch_w(e.3, s) + gap + ctx.tw(&e.0, size);
    match pos {
        LegendPos::None => area,
        LegendPos::Top | LegendPos::Bottom => {
            let max_rows = ((area.h * 0.3 / row_h).floor() as usize).max(1);
            let mut rows: Vec<Vec<(usize, f32)>> = vec![vec![]];
            let mut cur = 0.0f32;
            for (i, e) in entries.iter().enumerate() {
                let iw = item_w(ctx, e).min(area.w);
                let need = if cur > 0.0 { spacing + iw } else { iw };
                if cur > 0.0 && cur + need > area.w {
                    if rows.len() >= max_rows {
                        break;
                    }
                    rows.push(vec![]);
                    cur = 0.0;
                }
                cur += if cur > 0.0 { spacing + iw } else { iw };
                if let Some(r) = rows.last_mut() {
                    r.push((i, iw));
                }
            }
            let lh = rows.len() as f32 * row_h;
            let y0 = if pos == LegendPos::Bottom { area.bottom() - lh } else { area.y };
            for (ri, row) in rows.iter().enumerate() {
                let total: f32 = row.iter().map(|(_, w)| w).sum::<f32>() + spacing * row.len().saturating_sub(1) as f32;
                let mut x = area.x + (area.w - total).max(0.0) / 2.0;
                let yc = y0 + ri as f32 * row_h + row_h / 2.0;
                for &(i, iw) in row {
                    if let Some(e) = entries.get(i) {
                        draw_swatch(ctx, e.3, x, yc, s, e.1, e.2);
                        let sx = swatch_w(e.3, s) + gap;
                        let t = ctx.fit(&e.0, size, (iw - sx).max(0.0) + 0.5);
                        ctx.text(x + sx, yc, &t, size, TEXT, (HAlign::Left, VAlign::Middle));
                    }
                    x += iw + spacing;
                }
            }
            let used = lh + 4.0;
            if pos == LegendPos::Bottom { Bx { h: area.h - used, ..area } } else { Bx { y: area.y + used, h: area.h - used, ..area } }
        }
        LegendPos::Left | LegendPos::Right => {
            // Widest entry, capped at 35% of the area: once the cap is reached the rest cannot change it.
            let cap = area.w * 0.35;
            let mut colw = 0.0f32;
            for e in entries {
                if colw >= cap {
                    break;
                }
                colw = colw.max(item_w(ctx, e));
            }
            let colw = colw.min(cap);
            let max_rows = ((area.h / row_h).floor() as usize).max(1);
            let n = entries.len().min(max_rows);
            let lh = n as f32 * row_h;
            let y0 = area.y + (area.h - lh).max(0.0) / 2.0;
            let x0 = if pos == LegendPos::Right { area.right() - colw } else { area.x };
            for (i, e) in entries.iter().take(n).enumerate() {
                let yc = y0 + i as f32 * row_h + row_h / 2.0;
                draw_swatch(ctx, e.3, x0, yc, s, e.1, e.2);
                let sx = swatch_w(e.3, s) + gap;
                let t = ctx.fit(&e.0, size, (colw - sx).max(0.0) + 0.5);
                ctx.text(x0 + sx, yc, &t, size, TEXT, (HAlign::Left, VAlign::Middle));
            }
            let used = colw + 8.0;
            if pos == LegendPos::Right { Bx { w: area.w - used, ..area } } else { Bx { x: area.x + used, w: area.w - used, ..area } }
        }
    }
}
