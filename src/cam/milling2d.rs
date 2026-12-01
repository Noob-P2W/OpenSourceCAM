//! Bounded 2D tool-center cycles. All paths use the ordinary move, travel and fixture checks.
use super::*;
use crate::{model::Operation, operation::Direction, roughing::Span};
use std::sync::atomic::{AtomicBool, Ordering};
fn cancelled(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err("Machining cancelled".into())
    } else {
        Ok(())
    }
}
fn start(op: &Operation) -> f64 {
    op.settings.start_depth.unwrap_or(0.)
}
fn curve(op: &Operation) -> Vec<[f64; 3]> {
    if op.settings.path.is_empty() {
        vec![[op.x, op.y, 0.], [op.x + op.width, op.y, 0.]]
    } else {
        op.settings.path.clone()
    }
}
type FaceRegion = (Vec<Vec<[f64; 3]>>, f64);
pub(super) fn planar_rough(op: &Operation) -> bool {
    op.strategy == Strategy::AreaRough
        || (matches!(op.strategy, Strategy::Pocket | Strategy::StockRough) && op.has_chain())
}
fn face_region(op: &Operation) -> Result<FaceRegion, String> {
    let numeric_z = if matches!(
        op.strategy,
        Strategy::AreaRough | Strategy::StockRough | Strategy::Pocket
    ) {
        -op.depth
    } else {
        0.
    };
    let outer = if op.settings.path.is_empty() {
        vec![
            [op.x, op.y, numeric_z],
            [op.x + op.width, op.y, numeric_z],
            [op.x + op.width, op.y + op.height, numeric_z],
            [op.x, op.y + op.height, numeric_z],
        ]
    } else {
        op.settings.path.clone()
    };
    let mut rings = vec![outer];
    rings.extend(op.settings.islands.clone());
    let level = rings[0][0][2];
    if rings
        .iter()
        .flatten()
        .any(|p| !p.iter().all(|v| v.is_finite()) || (p[2] - level).abs() > 1e-6)
    {
        return Err("Select a horizontal planar target face".into());
    }
    Ok((
        rings,
        level + op.settings.height_offset.unwrap_or(0.) + op.settings.axial_allowance,
    ))
}
fn model_above(part: &crate::import::Part, floor: f64) -> impl Iterator<Item = Vec<[f64; 3]>> + '_ {
    part.geometry
        .mesh
        .triangles
        .iter()
        .filter_map(move |triangle| {
            let points = triangle.map(|i| part.point(part.geometry.mesh.vertices[i as usize]));
            if points.iter().all(|q| q[2] <= floor + 1e-6) {
                return None;
            }
            let mut polygon = Vec::new();
            for i in 0..3 {
                let a = points[i];
                let b = points[(i + 1) % 3];
                if a[2] > floor {
                    polygon.push(a);
                }
                if (a[2] > floor) != (b[2] > floor) {
                    let t = (floor - a[2]) / (b[2] - a[2]);
                    polygon.push(std::array::from_fn(|k| a[k] + t * (b[k] - a[k])));
                }
            }
            Some(polygon)
        })
}

fn finish_paths(
    p: &Project,
    op: &Operation,
    tool: &crate::model::Tool,
) -> Result<Vec<[[f64; 2]; 2]>, String> {
    let (rings, z) = face_region(op)?;
    let radius = tool.diameter / 2.;
    let spacing = tool.diameter * tool.step_over;
    if let Some(part) = p.part.as_ref().filter(|_| op.model_link.is_some()) {
        let outer = &rings[..1];
        let bounds: [[f64; 2]; 2] = std::array::from_fn(|axis| {
            let (lo, hi) = outer[0]
                .iter()
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), q| {
                    (lo.min(q[axis]), hi.max(q[axis]))
                });
            [lo - radius, hi + radius]
        });
        let obstacles: Vec<_> = model_above(part, z)
            .filter(|poly| {
                (0..2).all(|axis| {
                    !poly.iter().all(|q| q[axis] < bounds[axis][0])
                        && !poly.iter().all(|q| q[axis] > bounds[axis][1])
                })
            })
            .collect();
        return crate::planar::finish_raster(outer, radius, spacing, &obstacles);
    }
    crate::planar::raster(&rings, radius, spacing)
}

// Project geometry at each stepdown, keeping material above the cutting plane.
fn area_paths(
    p: &Project,
    op: &Operation,
    level: f64,
    cancel: &AtomicBool,
    entry: Option<Point3>,
    rest: Option<&crate::material::RemainingStock>,
) -> Result<Vec<Vec<Span>>, String> {
    let (mut rings, z) = face_region(op)?;
    let outside_clearing = op.strategy == Strategy::StockRough && op.has_chain();
    let contour_clearing = outside_clearing && !op.settings.outside_floor;
    let retained = contour_clearing.then(|| rings[0].clone());
    if op.model_link.is_some() {
        rings.truncate(1);
    }
    let tool = p.operation_tool(op)?;
    let stock_boundary = op
        .settings
        .clearing_boundary
        .map_or(op.model_link.is_some() || outside_clearing, |b| {
            b == crate::operation::ClearingBoundary::Stock
        });
    if stock_boundary {
        let allowance = tool.diameter / 2. + op.settings.radial_allowance;
        // The outer boundary is open to air: extend it so cutter centres can
        // overrun stock edges rather than leaving a tool-radius rim behind.
        let margin =
            2. * allowance + 2. * 2_f64.sqrt() * op.settings.surface_step.unwrap_or(0.25) + 0.5;
        let floor = rings[0][0][2];
        rings[0] = vec![
            [-margin, -margin, floor],
            [p.stock.width + margin, -margin, floor],
            [p.stock.width + margin, p.stock.height + margin, floor],
            [-margin, p.stock.height + margin, floor],
        ];
    }
    let mut obstacles: Vec<_> = retained.into_iter().collect();
    if let Some(part) = &p.part {
        let floor = if op.strategy == Strategy::StockRough && !outside_clearing {
            f64::NEG_INFINITY
        } else {
            level - op.settings.axial_allowance
        };
        obstacles.extend(model_above(part, floor));
    }
    if z > 1e-7 {
        return Err("2D offset clearing bottom must be at or below stock top".into());
    }
    let mut budget = crate::surface::Budget::new(cancel);
    if p.process == crate::process::Process::Milling
        && (outside_clearing
            || op.strategy == Strategy::Pocket
            || (op.strategy == Strategy::AreaRough
                && (op.model_link.is_some() || op.settings.rest_machining)))
        && obstacles
            .iter()
            .chain(&rings[1..])
            .map(Vec::len)
            .sum::<usize>()
            <= crate::exterior::MAX_EDGES
    {
        if !contour_clearing {
            crate::planar::validate_rings(&rings)?;
        }
        obstacles.extend(rings.drain(1..));
        return crate::exterior::paths(p, op, &rings[0], &obstacles, level, rest, &mut budget);
    }
    if op.settings.rest_machining {
        return Err("Rest machining exceeds the planar vector geometry limit".into());
    }
    let mut clearing = crate::roughing::Clearing::planar(
        &rings,
        &obstacles,
        tool.diameter / 2. + op.settings.radial_allowance,
        tool.diameter * tool.step_over.min(0.5),
        op.settings.surface_step.unwrap_or(0.25),
        p.process == crate::process::Process::Milling,
        cancel,
    )?;
    if op.strategy == Strategy::StockRough {
        clearing.exterior_only(p.stock.width, p.stock.height);
    }
    let reverse = op.settings.direction == Direction::Clockwise;
    clearing.layer_from(level, reverse, &mut budget, entry)
}
fn compensation(p: &Project, op: &Operation) -> Result<(f64, bool), String> {
    let tool = p.operation_tool(op)?;
    let radius = if op.strategy == Strategy::Chamfer {
        let record = p
            .library_tool(Some(op))?
            .ok_or("Select a measured chamfer mill")?;
        let contact = record.dimension("tip_diameter") / 2.
            + (crate::operation::chamfer_tip_depth(p, op)? - op.settings.axial_allowance)
                * (record.dimension("included_angle").to_radians() / 2.).tan();
        let width = op.settings.chamfer_width.unwrap_or(0.3);
        if contact < width {
            return Err(
                "Increase tip depth so the cutter reaches the requested chamfer width".into(),
            );
        }
        contact - width
    } else if op.strategy == Strategy::Trace && op.settings.trace_offset {
        tool.diameter / 2.
    } else if matches!(
        op.strategy,
        Strategy::InsideProfile | Strategy::OutsideProfile
    ) {
        let inward = if !op.settings.closed && op.model_link.is_some() {
            !op.settings.outside
        } else {
            op.strategy == Strategy::InsideProfile
        };
        return Ok((tool.diameter / 2. + op.settings.radial_allowance, inward));
    } else {
        0.
    };
    Ok((radius, !op.settings.outside))
}

fn compensated(p: &Project, op: &Operation) -> Result<Vec<[f64; 3]>, String> {
    let points = curve(op);
    let (radius, inward) = compensation(p, op)?;
    if radius < 1e-7 {
        return Ok(points);
    }
    crate::contour::offset(&points, op.settings.closed, radius, inward)
}

fn step_finishing_part<'a>(p: &'a Project, op: &Operation) -> Option<&'a crate::import::Part> {
    if op.model_link.is_none()
        || p.process != crate::process::Process::Milling
        || !matches!(
            op.strategy,
            Strategy::InsideProfile | Strategy::OutsideProfile | Strategy::Chamfer
        )
    {
        return None;
    }
    p.part.as_ref()
}

fn step_finishing_spans(
    p: &Project,
    op: &Operation,
    compensated: &[[f64; 3]],
) -> Result<Option<Vec<Span>>, String> {
    let Some(part) = step_finishing_part(p, op) else {
        return Ok(None);
    };
    let (distance, inward) = compensation(p, op)?;
    crate::step_edges::finishing_chain(
        part,
        &op.settings.path,
        compensated,
        op.settings.closed,
        inward,
        distance,
    )
}
pub(super) fn needs_stock_proof(op: &Operation) -> bool {
    !op.settings.precleared
        && (op.strategy == Strategy::SurfaceSmooth
            || matches!(
                op.strategy,
                Strategy::Bore
                    | Strategy::Circular
                    | Strategy::Thread
                    | Strategy::Engrave
                    | Strategy::Chamfer
                    | Strategy::Trace
            ))
}
pub(super) fn verify_stock(
    p: &Project,
    op: &Operation,
    index: usize,
    state: &mut crate::material::RemainingStock,
) -> Result<(), String> {
    if !needs_stock_proof(op) {
        return Ok(());
    }
    let tool = p.operation_tool(op)?;
    let clear = if op.strategy == Strategy::SurfaceSmooth {
        let (_, z) = face_region(op)?;
        z + tool.step_down >= -cleared_top(p, index) - EPS
            || finish_paths(p, op, &tool)?.iter().all(|[a, b]| {
                state.is_clear(
                    Point3 {
                        x: a[0],
                        y: a[1],
                        z: z + tool.step_down,
                    },
                    Point3 {
                        x: b[0],
                        y: b[1],
                        z: z + tool.step_down,
                    },
                    tool.diameter / 2.,
                    0.,
                )
            })
    } else if matches!(
        op.strategy,
        Strategy::Bore | Strategy::Circular | Strategy::Thread
    ) {
        let depth = op.depth - op.settings.axial_allowance;
        let low = op.width / 2.
            - (depth - start(op)) * op.settings.taper_angle.unwrap_or(0.).to_radians().tan();
        let engagement = if op.strategy == Strategy::Thread {
            0.
        } else {
            tool.diameter * tool.step_over.min(0.5)
        };
        if op.settings.outside {
            state.ring_clear(
                [op.x, op.y],
                low + op.settings.radial_allowance + engagement,
                op.width / 2. + 2. * tool.diameter,
                -depth,
            )
        } else {
            let pilot = (low - op.settings.radial_allowance - engagement).max(tool.diameter / 2.);
            state.is_clear(
                Point3 {
                    x: op.x,
                    y: op.y,
                    z: -depth,
                },
                Point3 {
                    x: op.x,
                    y: op.y,
                    z: -depth,
                },
                pilot,
                0.,
            )
        }
    } else {
        // Face clearing can prove exposure even if a conservative cell straddles
        // the selected edge. Otherwise every referenced cell must be exposed.
        if let Some(part) = step_finishing_part(p, op) {
            let points = &op.settings.path;
            let z = points[0][2];
            if z >= -cleared_top(p, index) - EPS {
                return Ok(());
            }
            let exact = crate::step_edges::finishing_chain(
                part,
                points,
                points,
                op.settings.closed,
                false,
                0.,
            )?;
            if let Some(exact) = exact {
                let sag = 0.001;
                let covered = crate::step_edges::proof_chords(&exact, sag).is_some_and(|chords| {
                    chords.into_iter().all(|[a, b]| {
                        state.is_clear(
                            Point3 {
                                x: a[0],
                                y: a[1],
                                z: a[2],
                            },
                            Point3 {
                                x: b[0],
                                y: b[1],
                                z: b[2],
                            },
                            sag,
                            0.,
                        )
                    })
                });
                return if covered {
                    Ok(())
                } else {
                    Err(
                        "Remaining stock is not proven clear/exposed along the selected STEP edge"
                            .into(),
                    )
                };
            }
        }
        let mut points = curve(op);
        if op.settings.closed && !points.is_empty() {
            points.push(points[0]);
        }
        points.windows(2).all(|pair| {
            let [a, b] = [pair[0], pair[1]];
            a[2].min(b[2]) >= -cleared_top(p, index) - EPS
                || state.is_clear(
                    Point3 {
                        x: a[0],
                        y: a[1],
                        z: a[2],
                    },
                    Point3 {
                        x: b[0],
                        y: b[1],
                        z: b[2],
                    },
                    0.,
                    0.,
                )
        })
    };
    if clear {
        Ok(())
    } else {
        Err("Remaining stock is not proven clear/exposed here; generate preceding roughing or confirm externally pre-cleared stock".into())
    }
}
pub(super) fn model_exterior(
    p: &Project,
    op: &Operation,
    cancel: &AtomicBool,
) -> Result<Vec<Vec<Span>>, String> {
    area_paths(p, op, -op.depth, cancel, None, None)
}
pub(super) fn clear_model_exterior(
    chains: &[Vec<Span>],
    z: f64,
    b: &mut Builder,
    cancel: &AtomicBool,
) -> Result<(), String> {
    for chain in chains {
        let layer: Vec<_> = chain.iter().map(|span| span.at_z(z)).collect();
        cut_clearing_spans(&layer, b, cancel, true)?;
    }
    b.retract()
}
pub(super) fn cut_chain(
    chain: &[Point3],
    b: &mut Builder,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let spans: Vec<_> = chain.windows(2).map(|p| Span::line(p[0], p[1])).collect();
    cut_spans(&spans, b, cancel)
}

fn span_tangent(span: Span) -> [f64; 2] {
    if let Some(arc) = span.arc {
        let sign = arc.sweep.signum();
        [
            -sign * (span.from.y - arc.center[1]),
            sign * (span.from.x - arc.center[0]),
        ]
    } else {
        [span.to.x - span.from.x, span.to.y - span.from.y]
    }
}

fn emit_span(b: &mut Builder, span: Span, smooth: bool, offset_pass: bool) -> Result<(), String> {
    // Vector offsets reserve a fixed interpolation error for the
    // cutter-clearance proof, including the G1 approximation.
    let tolerance = b.certificate_error - 0.0002;
    let tolerance = if offset_pass {
        tolerance.min(crate::exterior::SAG)
    } else {
        tolerance
    };
    if smooth {
        let tangent = span_tangent(span);
        let chord = if !offset_pass {
            None
        } else if let Some(arc) = span.arc {
            let [x, y] = [span.from.x - arc.center[0], span.from.y - arc.center[1]];
            let (parts, n) = Builder::arc_sampling(x.hypot(y), arc.sweep, tolerance)?;
            let (s, c) = (arc.sweep / (parts * n) as f64).sin_cos();
            Some([x * (c - 1.) - y * s, y * (c - 1.) + x * s])
        } else {
            Some(tangent)
        };
        b.restart_at_reversal(tangent, chord)?;
    }
    if let Some(arc) = span.arc {
        b.arc_xy(arc.center, arc.sweep, span.to.z, tolerance)
    } else {
        b.feed_cut(span.to.x, span.to.y, span.to.z)
    }
}

pub(super) fn cut_spans(
    spans: &[Span],
    b: &mut Builder,
    cancel: &AtomicBool,
) -> Result<(), String> {
    cut_clearing_spans(spans, b, cancel, false)
}

fn enter_clearing(
    b: &mut Builder,
    from: Point3,
    edge: Span,
    cancel: &AtomicBool,
) -> Result<(), String> {
    if !b.ramp_clearing {
        return b.enter(from.x, from.y, from.z);
    }
    let xy = [from.x, from.y];
    let radius = b.cutter.map_or(0., |t| t.radius) + b.certificate_error;
    let top = b.remaining.top(xy, xy, radius).unwrap_or(0.).max(from.z);
    if top <= from.z + EPS {
        return b.enter(from.x, from.y, from.z);
    }
    // Stay on the approved tool-centre path, including any compensated arc.
    // If entry begins near a span end, use the span backwards first.
    let mut end = edge.to;
    if edge.arc.is_none() && from.distance(edge.from) > from.distance(end) {
        end = edge.from;
    }
    let length = if let Some(arc) = edge.arc {
        let r = (from.x - arc.center[0]).hypot(from.y - arc.center[1]);
        let (parts, segments) = Builder::arc_sampling(r, arc.sweep, 0.001)?;
        let count = (parts * segments) as f64;
        2. * r * count * (arc.sweep.abs() / (2. * count)).sin()
    } else {
        from.distance(end)
    };
    let passes = ((top - from.z) / (length * b.ramp_angle.to_radians().tan()))
        .ceil()
        .max(1.);
    if !passes.is_finite() || passes > MAX_LAYERS as f64 {
        return Err("Ramp entry needs a longer cutter path or a smaller stepdown".into());
    }
    // Always return to the original entry point at the cutting depth.
    let passes = (passes as usize).next_multiple_of(2);
    b.enter(from.x, from.y, top)?;
    let feed = b.feed;
    b.feed = b.ramp_feed.min(feed);
    for pass in 1..=passes {
        cancelled(cancel)?;
        let z = top + (from.z - top) * pass as f64 / passes as f64;
        let point = if pass % 2 == 1 { end } else { from };
        if let Some(arc) = edge.arc {
            b.arc_xy(
                arc.center,
                if pass % 2 == 1 { arc.sweep } else { -arc.sweep },
                z,
                0.001,
            )?;
        } else {
            b.feed_cut(point.x, point.y, z)?;
        }
    }
    b.feed = feed;
    Ok(())
}

fn cut_clearing_spans(
    spans: &[Span],
    b: &mut Builder,
    cancel: &AtomicBool,
    offset_pass: bool,
) -> Result<(), String> {
    // A closed chain may start at a different span boundary without reversing
    // the milling direction or splitting an analytical arc.
    let start = if spans.len() >= 3 && spans[0].from.distance(spans.last().unwrap().to) < 1e-7 {
        spans
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, c)| {
                b.position
                    .distance(a.from)
                    .total_cmp(&b.position.distance(c.from))
            })
            .unwrap()
            .0
    } else {
        0
    };
    let radius = b.cutter.map_or(0., |t| t.radius) + b.certificate_error;
    let spacing = radius.max(0.25);
    let smooth = offset_pass || spans.iter().any(|span| span.arc.is_some());
    let mut attached = false;
    let mut air = Vec::new();
    let mut air_length = 0.;
    for &edge in spans[start..].iter().chain(&spans[..start]) {
        // Classify arcs as a whole. Inflate the chord by its sagitta to cover
        // the true swept arc, including a controller's native interpolation.
        let count = if edge.arc.is_some() {
            1
        } else {
            (edge.from.distance(edge.to) / spacing).ceil().max(1.) as usize
        };
        if count > MAX_ROWS {
            return Err("Clearing span exceeds its subdivision budget".into());
        }
        let mut pending: Option<Span> = None;
        for i in 0..count {
            cancelled(cancel)?;
            let span = if count == 1 {
                edge
            } else {
                let point = |t: f64| Point3 {
                    x: edge.from.x + (edge.to.x - edge.from.x) * t,
                    y: edge.from.y + (edge.to.y - edge.from.y) * t,
                    z: edge.from.z + (edge.to.z - edge.from.z) * t,
                };
                Span::line(
                    point(i as f64 / count as f64),
                    point((i + 1) as f64 / count as f64),
                )
            };
            let proof_radius = radius + span.arc.map_or(0., |arc| arc.sag);
            if b.remaining.is_clear(span.from, span.to, proof_radius, 0.) {
                if let Some(cut) = pending.take() {
                    emit_span(b, cut, smooth, offset_pass)?;
                }
                if attached {
                    air_length += span.from.distance(span.to);
                    if air.len() >= MAX_MOVES {
                        return Err("Clearing air links exceed the path point budget".into());
                    }
                    air.push(span);
                }
                continue;
            }
            if let Some(cut) = pending.as_mut() {
                cut.to = span.to;
                continue;
            }
            if attached
                && (air_length <= 4. * radius
                    || b.ramp_clearing
                    || !b.cleared_link(span.from, air_length, !smooth)?)
            {
                for &link in &air {
                    emit_span(b, link, smooth, offset_pass)?;
                }
            }
            air.clear();
            air_length = 0.;
            if !attached {
                enter_clearing(b, span.from, edge, cancel)?;
                attached = true;
            }
            pending = Some(span);
        }
        if let Some(cut) = pending {
            emit_span(b, cut, smooth, offset_pass)?;
        }
    }
    if !offset_pass {
        b.retract()?;
    }
    Ok(())
}
fn contour_target(op: &Operation) -> Option<f64> {
    (op.has_chain()
        && matches!(
            op.strategy,
            Strategy::InsideProfile | Strategy::OutsideProfile
        ))
    .then(|| {
        curve(op)[0][2]
            + op.settings.height_offset.unwrap_or(-op.depth)
            + op.settings.axial_allowance
    })
}
pub(super) fn validate(p: &Project, op: &Operation, index: usize) -> Result<(), String> {
    let tool = p.operation_tool(op)?;
    validate_cutting_tool(&tool)?;
    let depth = if op.has_chain()
        && matches!(
            op.strategy,
            Strategy::InsideProfile | Strategy::OutsideProfile
        ) {
        op.settings.height_offset.map_or(op.depth, |h| -h) - op.settings.axial_allowance
    } else {
        crate::operation::chamfer_tip_depth(p, op)? - op.settings.axial_allowance
    };
    if op.strategy == Strategy::SurfaceSmooth || planar_rough(op) {
        if planar_rough(op) && (op.settings.spring_passes > 0 || op.settings.finish_feed.is_some())
        {
            return Err("2D offset clearing has no separate finishing/spring pass; add a contour or planar finishing operation".into());
        }
        if op.strategy == Strategy::SurfaceSmooth && op.settings.spring_passes > 0 {
            return Err("Planar finishing does not use contour spring passes; add another finishing operation".into());
        }
        if op.strategy == Strategy::StockRough
            && (!op.settings.closed || op.settings.path.len() < 3)
        {
            return Err("Outside clearing requires a closed planar contour".into());
        }
        if op.strategy == Strategy::StockRough
            && op.settings.clearing_boundary == Some(crate::operation::ClearingBoundary::Selected)
        {
            return Err(
                "Outside clearing uses the stock boundary around the retained island".into(),
            );
        }
        if planar_rough(op) && op.settings.entry == crate::operation::Entry::Helix {
            return Err("Selected clearing regions support ramp or plunge entry".into());
        }
        if op.strategy == Strategy::Pocket
            && op.settings.pocket_pattern != crate::operation::PocketPattern::Offset
        {
            return Err("Selected pocket regions use offset passes; use numeric pocket geometry for raster passes".into());
        }
        let (rings, z) = face_region(op)?;
        if rings.iter().flatten().any(|q| !p.stock.contains(*q, 0.002)) {
            return Err(
                "The selected surface extends outside physical stock; fit the blank in Setup"
                    .into(),
            );
        }
        if let Some(record) = p.library_tool(Some(op))? {
            if -z
                > record
                    .dimension("stickout")
                    .min(record.dimension("flute_length"))
                    + EPS
            {
                return Err("Planar machining exceeds measured cutter reach".into());
            }
        }
        if z > op.settings.clearance.unwrap_or(p.clearance) || z < -p.stock.thickness - EPS {
            return Err("Planar machining height is outside stock/clearance limits".into());
        }
        if planar_rough(op) {
            if op.settings.height_offset.unwrap_or(0.) < 0. {
                return Err("2D offset clearing cannot cut below the selected face".into());
            }
            if (-z / tool.step_down).ceil() > MAX_LAYERS as f64 {
                return Err("Too many area roughing depth passes".into());
            }
            area_paths(p, op, z, &AtomicBool::new(false), None, None)?;
        } else {
            finish_paths(p, op, &tool)?;
        }
        return Ok(());
    }
    if !(op.has_chain()
        && op.settings.height_offset.is_some()
        && matches!(
            op.strategy,
            Strategy::InsideProfile | Strategy::OutsideProfile
        ))
    {
        positive(
            depth - start(op),
            "Depth below operation top",
            p.stock.thickness,
        )?;
    }
    if start(op) < 0. || depth > p.stock.thickness + EPS || !op.x.is_finite() || !op.y.is_finite() {
        return Err("Invalid operation heights or center".into());
    }
    let clearance = op.settings.clearance.unwrap_or(p.clearance);
    if op.settings.retract.unwrap_or(clearance) > clearance {
        return Err("Retract height cannot exceed clearance".into());
    }
    let effective_top = if matches!(op.strategy, Strategy::Slot | Strategy::SmoothRough) {
        material_top(p, index)
    } else {
        start(op)
    };
    let axial_travel = contour_target(op).map_or(depth - effective_top, |target| {
        if op.settings.precleared {
            0.
        } else {
            (-material_top(p, index) - target).max(0.)
        }
    });
    if (axial_travel / tool.step_down).ceil() > MAX_LAYERS as f64 {
        return Err("Too many depth passes (maximum 2,000)".into());
    }
    let reach = if op.has_chain() {
        depth - curve(op).iter().map(|p| p[2]).fold(0., f64::min)
    } else {
        depth
    };
    if let Some(record) = p.library_tool(Some(op))? {
        if reach > record.dimension("stickout") + EPS
            || (op.strategy != Strategy::Thread && reach > record.dimension("flute_length") + EPS)
        {
            return Err("Cut depth exceeds tool stickout or flute length".into());
        }
    }
    if matches!(
        op.strategy,
        Strategy::Thread | Strategy::Engrave | Strategy::Chamfer
    ) && p.library_tool(Some(op))?.is_none()
    {
        return Err(
            "Select a measured library cutter for thread milling, engraving or chamfering".into(),
        );
    }
    if let Some(id) = op.settings.machining_face {
        crate::faces::face_level(
            p.part
                .as_ref()
                .ok_or("Selected face requires a workpiece")?,
            id,
        )?;
    }
    if matches!(
        op.strategy,
        Strategy::Trace | Strategy::Engrave | Strategy::Chamfer
    ) && start(op) != 0.
    {
        return Err(
            "Chain heights already define the operation top; leave Top depth at zero".into(),
        );
    }
    if op.has_chain() {
        if op.strategy.is_curve() && op.settings.radial_allowance != 0. {
            return Err("Tool-center chains do not use radial stock allowance".into());
        }
        let points = compensated(p, op)?;
        if points.iter().flatten().any(|v| !v.is_finite()) {
            return Err("Chain coordinates must be finite".into());
        }

        if points.len() < 2 {
            return Err("Select a chain with at least two points".into());
        }
        if points.windows(2).any(|s| s[0] == s[1]) {
            return Err("Contour has consecutive duplicate points".into());
        }
        if op.strategy == Strategy::Slot && (op.height - tool.diameter).abs() > 0.002 {
            return Err("Centerline slotting needs a cutter matching the slot width; use Pocket to clear a wider slot".into());
        }
        if (op.strategy == Strategy::Slot && points.iter().any(|v| v[2].abs() > EPS))
            || (op.strategy == Strategy::Chamfer
                && points.iter().any(|v| (v[2] - points[0][2]).abs() > EPS))
        {
            return Err(
                "Slot and chamfer chains must be flat; use Trace for varying-Z chains".into(),
            );
        }
        let radius = tool.diameter / 2.;
        if op.strategy == Strategy::OutsideProfile
            && curve(op)
                .iter()
                .any(|q| q[0] < 0. || q[1] < 0. || q[0] > p.stock.width || q[1] > p.stock.height)
        {
            return Err("The retained contour extends outside stock".into());
        }
        if op.strategy == Strategy::InsideProfile {
            if let Some(spans) = step_finishing_spans(p, op, &points)? {
                let sag = 0.0002;
                // The convex stock contains each swept chord, including the
                // chordal allowance that encloses its exact arc.
                if !crate::step_edges::proof_chords(&spans, sag).is_some_and(|chords| {
                    chords.iter().flatten().all(|q| {
                        p.stock
                            .contains_disc([q[0], q[1], q[2] - depth], radius + sag)
                    })
                }) {
                    return Err(
                        "Circular STEP contour cutter footprint extends outside the physical blank"
                            .into(),
                    );
                }
            }
        }
        for q in points {
            if -depth + q[2] < -p.stock.thickness - EPS || -depth + q[2] > clearance {
                return Err("Chain depth extends outside supported stock heights".into());
            }
            if !matches!(op.strategy, Strategy::OutsideProfile | Strategy::Chamfer)
                && !(op.strategy == Strategy::Trace && op.settings.trace_offset)
                && !p.stock.contains_disc([q[0], q[1], -depth + q[2]], radius)
            {
                return Err("Contour cutter footprint extends outside the physical blank".into());
            }
        }
        if matches!(op.strategy, Strategy::Engrave | Strategy::Chamfer) {
            let record = p.library_tool(Some(op))?.unwrap();
            if op.strategy == Strategy::Chamfer
                && op.settings.chamfer_angle.is_some_and(|a| {
                    (record.dimension("included_angle") - (180. - 2. * a)).abs() > 0.5
                })
            {
                return Err("Choose a chamfer mill matching the measured chamfer angle".into());
            }
            let radius = record.dimension("tip_diameter") / 2.
                + (depth - start(op))
                    * (record.dimension("included_angle").to_radians() / 2.).tan();
            if radius > tool.diameter / 2. + EPS {
                return Err("V-cutter penetration exceeds its cutting cone".into());
            }
        }
    } else if op.strategy.is_round() {
        positive(op.width, "Bore diameter", p.stock.width.max(p.stock.height))?;
        if !op.settings.outside && op.width <= tool.diameter + 2. * op.settings.radial_allowance {
            return Err("Bore must be wider than the cutter and allowance".into());
        }
        let taper = op.settings.taper_angle.unwrap_or(0.);
        if op.strategy == Strategy::Circular && taper != 0. {
            return Err(
                "Use Bore finishing for tapered walls; Circular milling requires a cylindrical wall"
                    .into(),
            );
        }
        if taper < 0. || ((op.strategy == Strategy::Thread || op.settings.outside) && taper != 0.) {
            return Err("Only inward cylindrical/conical bore walls are supported; thread cycles require a cylindrical bore".into());
        }
        let low = op.width / 2. - (depth - start(op)) * taper.to_radians().tan();
        if !op.settings.outside && low <= tool.diameter / 2. + op.settings.radial_allowance {
            return Err("Taper leaves insufficient room for the cutter at the bottom".into());
        }
        let extra = if op.strategy == Strategy::Thread {
            op.settings.thread_depth.unwrap_or(0.3)
        } else {
            0.
        };
        let r = op.width / 2. + if op.settings.outside { 0. } else { extra };
        if op.x - r < 0.
            || op.y - r < 0.
            || op.x + r > p.stock.width
            || op.y + r > p.stock.height
            || !p.stock.contains_disc([op.x, op.y, -depth], r)
        {
            return Err("Circular cut extends outside the physical blank".into());
        }
        if op.strategy == Strategy::Thread {
            if op.settings.finish_feed.is_some() {
                return Err("Thread milling uses cutting feed, not a separate finish feed".into());
            }
            if op.settings.spring_passes != 0 {
                return Err("Use a separate thread operation for a repeat pass".into());
            }
            let record = p.library_tool(Some(op))?.unwrap();
            let thread_depth = op.settings.thread_depth.unwrap_or(0.3);
            if thread_depth > record.dimension("tooth_height")
                || thread_depth <= op.settings.radial_allowance
            {
                return Err("Radial thread depth must fit the measured tooth height and exceed stock allowance".into());
            }
            let pitch = op
                .settings
                .pitch
                .unwrap_or(record.dimension("thread_pitch"));
            if (record.dimension("thread_pitch") - pitch).abs() > 0.0001 {
                return Err(
                    "Operation pitch must match the thread mill's measured thread pitch".into(),
                );
            }
            if extra > (tool.diameter - record.dimension("neck_diameter")) / 2. {
                return Err(
                    "Thread depth would drive the tool neck into the existing bore wall".into(),
                );
            }
        }
    } else {
        positive(op.width, "Roughing width", p.stock.width)?;
        positive(op.height, "Roughing height", p.stock.height)?;
        if op.x < 0.
            || op.y < 0.
            || op.x + op.width > p.stock.width
            || op.y + op.height > p.stock.height
        {
            return Err("Roughing region extends outside stock".into());
        }
        if op.width < tool.diameter * 2. + 2. * op.settings.radial_allowance
            || op.height < tool.diameter * 2. + 2. * op.settings.radial_allowance
        {
            return Err("Smooth roughing needs a region at least two cutter diameters wide; use Offset pocket for smaller regions".into());
        }
        if tool.step_over > 0.4 {
            return Err(
                "Smooth roughing forward advance must be at most 40% of cutter diameter".into(),
            );
        }
        for xy in [
            [op.x, op.y],
            [op.x + op.width, op.y],
            [op.x, op.y + op.height],
            [op.x + op.width, op.y + op.height],
        ] {
            if !p.stock.contains_disc([xy[0], xy[1], -depth], 0.) {
                return Err("Roughing region extends outside the physical blank".into());
            }
        }
    }
    Ok(())
}
fn segments(radius: f64, tolerance: f64) -> Result<usize, String> {
    let n = (std::f64::consts::TAU
        / (2. * (1. - (tolerance / radius).min(1.)).acos()).min(std::f64::consts::TAU / 24.))
    .ceil() as usize;
    if n > 4096 {
        Err("Circular cut exceeds 4,096 segments per revolution".into())
    } else {
        Ok(n.max(24))
    }
}
fn finish_circle(
    b: &mut Builder,
    center: [f64; 2],
    radius: f64,
    z: f64,
    phase: f64,
    tolerance: f64,
    sign: f64,
) -> Result<(), String> {
    let _ = phase;
    if ((b.position.x - center[0]).hypot(b.position.y - center[1]) - radius).abs() > 1e-5 {
        return Err("Finish circle start differs from its radius".into());
    }
    b.arc_xy(center, sign * std::f64::consts::TAU, z, tolerance)
}
// Quarter-circle entry/exit tangent to the finished wall. All points remain on
// the cleared side: inside a bore, outside a boss. This is computed independently
// from public machining guidance; it does not use controller cutter compensation.
#[derive(Clone, Copy)]
struct WallLead {
    wall: [f64; 2],
    radius: f64,
    phase: f64,
    lead: f64,
    z: f64,
    sign: f64,
    outside: bool,
    tolerance: f64,
}
impl WallLead {
    fn draw(self, b: &mut Builder, enter: bool) -> Result<(), String> {
        let Self {
            wall,
            radius,
            phase,
            lead,
            z,
            sign,
            outside,
            tolerance,
        } = self;
        let radial = [phase.cos(), phase.sin()];
        let tangent = [-phase.sin(), phase.cos()];
        let side = if outside { 1. } else { -1. };
        let center = [
            wall[0] + (radius + side * lead) * radial[0],
            wall[1] + (radius + side * lead) * radial[1],
        ];
        let sweep = if outside { -sign } else { sign } * std::f64::consts::FRAC_PI_2;
        if enter {
            let start = [
                wall[0] + (radius + side * lead) * radial[0] - sign * lead * tangent[0],
                wall[1] + (radius + side * lead) * radial[1] - sign * lead * tangent[1],
            ];
            b.enter(start[0], start[1], z)?;
        }
        b.arc_xy(center, sweep, z, tolerance)
    }
}
pub(super) fn generate(
    p: &Project,
    op: &Operation,
    index: usize,
    b: &mut Builder,
    cancel: &AtomicBool,
) -> Result<(), String> {
    cancelled(cancel)?;
    let tool = p.operation_tool(op)?;
    let depth = if op.has_chain()
        && matches!(
            op.strategy,
            Strategy::InsideProfile | Strategy::OutsideProfile
        ) {
        op.settings.height_offset.map_or(op.depth, |h| -h) - op.settings.axial_allowance
    } else {
        crate::operation::chamfer_tip_depth(p, op)? - op.settings.axial_allowance
    };
    let top = if matches!(op.strategy, Strategy::SmoothRough | Strategy::Slot) {
        material_top(p, index)
    } else {
        start(op)
    };
    if op.strategy == Strategy::SurfaceSmooth || planar_rough(op) {
        if op.strategy == Strategy::StockRough
            && (!op.settings.closed || op.settings.path.len() < 3)
        {
            return Err("Outside clearing requires a closed planar contour".into());
        }
        let (_, z) = face_region(op)?;
        let paths = if op.strategy == Strategy::SurfaceSmooth {
            finish_paths(p, op, &tool)?
        } else {
            Vec::new()
        };
        if op.strategy == Strategy::SurfaceSmooth {
            b.feed = op.settings.finish_feed.unwrap_or(tool.feed);
        }
        let layers = if planar_rough(op) {
            (((-z - material_top(p, index)).max(0.) / tool.step_down).ceil() as usize).max(1)
        } else {
            1
        };
        for layer in 1..=layers {
            let level = if planar_rough(op) {
                -(material_top(p, index) + layer as f64 * tool.step_down).min(-z)
            } else {
                z
            };
            if planar_rough(op) {
                for chain in area_paths(
                    p,
                    op,
                    level,
                    cancel,
                    op.settings.optimize_links.then_some(b.position),
                    op.settings.rest_machining.then_some(&b.remaining),
                )? {
                    cut_clearing_spans(
                        &chain,
                        b,
                        cancel,
                        op.strategy != Strategy::AreaRough
                            || op.model_link.is_some()
                            || op.settings.rest_machining,
                    )?;
                }
                continue;
            }
            for &[mut a, mut c] in &paths {
                cancelled(cancel)?;
                if (op.settings.raster == crate::operation::Raster::PositiveX && a[0] > c[0])
                    || (op.settings.raster == crate::operation::Raster::NegativeX && a[0] < c[0])
                {
                    std::mem::swap(&mut a, &mut c);
                }
                let target = Point3 {
                    x: a[0],
                    y: a[1],
                    z: level,
                };
                // A finishing raster may stay down only through proven air.
                // Include the shaft/holder and fixtures, never just endpoints.
                let stay = op.settings.optimize_links
                    && op.settings.raster == crate::operation::Raster::Bidirectional
                    && (b.position.z - level).abs() < 1e-7
                    && b.stock_height([b.position.x, b.position.y], a)
                        .is_some_and(|h| h <= level + 1e-8);
                if stay {
                    b.feed_cut(a[0], a[1], level)?;
                } else {
                    b.enter(a[0], a[1], level)?;
                }
                b.feed_cut(c[0], c[1], target.z)?;
            }
        }
        b.retract()?;
        b.feed = tool.feed;
        return Ok(());
    }
    let layers = (((depth - top) / tool.step_down).ceil() as usize).max(1);
    if op.has_chain() {
        let mut points = compensated(p, op)?;

        let mut exact = step_finishing_spans(p, op, &points)?;
        let area = (0..points.len())
            .map(|i| {
                let a = points[i];
                let c = points[(i + 1) % points.len()];
                a[0] * c[1] - c[0] * a[1]
            })
            .sum::<f64>();
        let reverse = if op.settings.optimize_entry && !op.settings.closed {
            let point = |q: [f64; 3]| Point3 {
                x: q[0],
                y: q[1],
                z: b.position.z,
            };
            b.position.distance(point(*points.last().unwrap()))
                < b.position.distance(point(points[0]))
        } else if op.settings.closed {
            (area < 0.) != (op.settings.direction == Direction::Clockwise)
        } else {
            op.settings.direction == Direction::Clockwise
        };
        if reverse {
            if let Some(spans) = &mut exact {
                spans.reverse();
                for span in spans {
                    std::mem::swap(&mut span.from, &mut span.to);
                    if let Some(arc) = &mut span.arc {
                        arc.sweep = -arc.sweep;
                    }
                }
            }
            if op.settings.closed {
                points[1..].reverse();
            } else {
                points.reverse();
            }
        }
        if op.settings.closed && !points.is_empty() {
            let nearest = (0..points.len())
                .min_by(|a, c| {
                    let distance = |q: [f64; 3]| (q[0] - b.position.x).hypot(q[1] - b.position.y);
                    distance(points[*a]).total_cmp(&distance(points[*c]))
                })
                .unwrap();
            points.rotate_left(nearest);
        }
        if let Some(spans) = exact.as_mut().filter(|_| op.settings.closed) {
            if spans.len() == 1 {
                let span = &mut spans[0];
                if let Some(arc) = &span.arc {
                    let phase = (points[0][1] - arc.center[1]).atan2(points[0][0] - arc.center[0]);
                    let r = (span.from.x - arc.center[0]).hypot(span.from.y - arc.center[1]);
                    span.from.x = arc.center[0] + r * phase.cos();
                    span.from.y = arc.center[1] + r * phase.sin();
                    span.to = span.from;
                }
            } else if let Some((start, _)) = spans.iter().enumerate().min_by(|(_, a), (_, c)| {
                b.position
                    .distance(a.from)
                    .total_cmp(&b.position.distance(c.from))
            }) {
                spans.rotate_left(start);
            }
        }
        let target = contour_target(op);
        let axial_top = -material_top(p, index);
        let layers = target.map_or(layers, |z| {
            if op.settings.precleared {
                1
            } else {
                (((axial_top - z).max(0.) / tool.step_down).ceil() as usize).max(1)
            }
        });
        for layer in 1..=layers {
            cancelled(cancel)?;
            let z = if let Some(target) = target {
                let absolute = if op.settings.precleared {
                    target
                } else {
                    (axial_top - layer as f64 * tool.step_down).max(target)
                };
                absolute - points[0][2]
            } else if depth <= 0. {
                -depth
            } else {
                -(top + layer as f64 * tool.step_down).min(depth)
            };
            let first = if let Some(spans) = &exact {
                Point3 {
                    z: z + spans[0].from.z,
                    ..spans[0].from
                }
            } else {
                Point3 {
                    x: points[0][0],
                    y: points[0][1],
                    z: z + points[0][2],
                }
            };
            b.enter(first.x, first.y, first.z)?;
            let passes = if layer == layers {
                1 + op.settings.spring_passes
            } else {
                1
            };
            for pass in 0..passes {
                if layer == layers {
                    b.feed = op.settings.finish_feed.unwrap_or(tool.feed)
                }
                if let Some(spans) = &exact {
                    for span in spans {
                        emit_span(b, span.at_z(first.z), false, false)?;
                    }
                } else {
                    for q in points.iter().skip(1) {
                        b.feed_cut(q[0], q[1], z + q[2])?;
                    }
                    if op.settings.closed {
                        b.feed_cut(first.x, first.y, first.z)?;
                    }
                }
                if !op.settings.closed && pass + 1 < passes {
                    b.enter(first.x, first.y, first.z)?;
                }
            }
            b.feed = tool.feed;
            b.retract()?;
        }
        return Ok(());
    }
    if op.strategy.is_round() {
        let r = if op.settings.outside {
            op.width / 2. + tool.diameter / 2. + op.settings.radial_allowance
        } else {
            op.width / 2. - tool.diameter / 2. - op.settings.radial_allowance
        };
        let tolerance = op.settings.path_tolerance.unwrap_or(0.01);
        let clockwise = op.settings.direction == Direction::Clockwise;
        let sign = if clockwise { -1. } else { 1. };
        if op.strategy == Strategy::Circular {
            for layer in 1..=layers {
                cancelled(cancel)?;
                let d = (top + layer as f64 * tool.step_down).min(depth);
                let radius =
                    r - (d - top) * op.settings.taper_angle.unwrap_or(0.).to_radians().tan();
                let lead = WallLead {
                    wall: [op.x, op.y],
                    radius,
                    phase: 0.,
                    lead: (tool.diameter * 0.25).min(radius * 0.5),
                    z: -d,
                    sign,
                    outside: op.settings.outside,
                    tolerance,
                };
                let wall_feed = if layer == layers {
                    op.settings.finish_feed.unwrap_or(tool.feed)
                } else {
                    tool.feed
                };
                b.feed = b.lead_in_feed.min(wall_feed);
                lead.draw(b, true)?;
                b.feed = wall_feed;
                for _ in 0..(1 + if layer == layers {
                    op.settings.spring_passes
                } else {
                    0
                }) {
                    b.circle(op.x, op.y, radius, -d, clockwise, tolerance)?;
                }
                b.feed = b.lead_out_feed.min(wall_feed);
                lead.draw(b, false)?;
                b.feed = tool.feed;
                b.retract()?;
            }
            return Ok(());
        }
        let phase;
        b.feed = b.lead_in_feed;
        if op.settings.outside {
            b.enter(op.x + r + tool.diameter / 2., op.y, -top)?;
        } else {
            b.enter(op.x, op.y, -top)?;
        }
        b.feed_cut(op.x + r, op.y, -top)?;
        {
            let pitch = if op.strategy == Strategy::Thread {
                op.settings.pitch.unwrap_or(
                    p.library_tool(Some(op))?
                        .map_or(1., |t| t.dimension("thread_pitch")),
                )
            } else {
                tool.step_down
            };
            let turns = (depth - top) / pitch;
            phase = sign * std::f64::consts::TAU * turns;
            let extra = if op.strategy == Strategy::Thread {
                op.settings.thread_depth.unwrap_or(0.3)
            } else {
                0.
            };
            let radius = r + if op.settings.outside { -extra } else { extra };
            b.feed_cut(op.x + radius, op.y, -top)?;
            b.feed = tool.feed;
            let steps = (turns * segments(radius, tolerance)? as f64).ceil() as usize;
            if steps > MAX_MOVES {
                return Err(
                    "Helical cut exceeds the move budget; increase pitch or tolerance".into(),
                );
            }
            if op.settings.taper_angle.unwrap_or(0.) == 0. {
                b.arc_xy([op.x, op.y], phase, -depth, tolerance)?;
            } else {
                for i in 1..=steps {
                    if i % 256 == 0 {
                        cancelled(cancel)?
                    }
                    let t = i as f64 / steps as f64;
                    let d = top + (depth - top) * t;
                    let a = sign * std::f64::consts::TAU * turns * t;
                    let radius = radius
                        - (d - top) * op.settings.taper_angle.unwrap_or(0.).to_radians().tan();
                    b.feed_cut(op.x + radius * a.cos(), op.y + radius * a.sin(), -d)?;
                }
            }
            if op.strategy != Strategy::Thread {
                let radius =
                    r - (depth - top) * op.settings.taper_angle.unwrap_or(0.).to_radians().tan();
                b.feed = op.settings.finish_feed.unwrap_or(tool.feed);
                finish_circle(b, [op.x, op.y], radius, -depth, phase, tolerance, sign)?;
            }
        }
        if op.strategy != Strategy::Thread {
            let radius =
                r - (depth - top) * op.settings.taper_angle.unwrap_or(0.).to_radians().tan();
            for _ in 0..op.settings.spring_passes {
                b.feed = op.settings.finish_feed.unwrap_or(tool.feed);
                finish_circle(b, [op.x, op.y], radius, -depth, phase, tolerance, sign)?
            }
        }
        b.feed = b
            .lead_out_feed
            .min(op.settings.finish_feed.unwrap_or(tool.feed));
        let exit_radius = r + tool.diameter / 2.;
        b.feed_cut(
            if op.settings.outside {
                op.x + exit_radius * phase.cos()
            } else {
                op.x
            },
            if op.settings.outside {
                op.y + exit_radius * phase.sin()
            } else {
                op.y
            },
            -depth,
        )?;
        b.feed = tool.feed;
        b.retract()?;
        return Ok(());
    }
    // A translating circular motion gives smooth trochoidal rows. This is not a
    // constant-engagement solver; finish the boundary separately at each layer.
    let radius = tool.diameter / 2.;
    let offset = radius + op.settings.radial_allowance;
    let x0 = op.x + offset;
    let y0 = op.y + offset;
    let x1 = op.x + op.width - offset;
    let y1 = op.y + op.height - offset;
    let rows = ((y1 - y0 - 2. * radius) / (tool.diameter * tool.step_over))
        .ceil()
        .max(1.) as usize;
    let turns = ((x1 - x0 - 2. * radius) / (tool.diameter * tool.step_over))
        .ceil()
        .max(1.) as usize;
    if rows > MAX_ROWS || turns > MAX_ROWS {
        return Err("Smooth roughing exceeds its row/loop budget".into());
    }
    let n = segments(radius, op.settings.path_tolerance.unwrap_or(0.01))?;
    for layer in 1..=layers {
        cancelled(cancel)?;
        let z = -(top + layer as f64 * tool.step_down).min(depth);
        for row in 0..=rows {
            let cy = y0 + radius + (y1 - y0 - 2. * radius) * row as f64 / rows as f64;
            let (a, d) = if row % 2 == 0 {
                (x0 + radius, x1 - radius)
            } else {
                (x1 - radius, x0 + radius)
            };
            b.enter(a + radius, cy, z)?;
            for i in 1..=turns * n {
                if i % 256 == 0 {
                    cancelled(cancel)?
                }
                let t = i as f64 / (turns * n) as f64;
                let angle = std::f64::consts::TAU
                    * turns as f64
                    * t
                    * if op.settings.direction == Direction::Clockwise {
                        -1.
                    } else {
                        1.
                    };
                let cx = a + (d - a) * t;
                b.feed_cut(cx + radius * angle.cos(), cy + radius * angle.sin(), z)?;
            }
            b.retract()?;
        }
        b.enter(x0, y0, z)?;
        let corners = if op.settings.direction == Direction::Clockwise {
            [(x0, y1), (x1, y1), (x1, y0), (x0, y0)]
        } else {
            [(x1, y0), (x1, y1), (x0, y1), (x0, y0)]
        };
        for _pass in 0..(1 + if layer == layers {
            op.settings.spring_passes
        } else {
            0
        }) {
            if layer == layers {
                b.feed = op.settings.finish_feed.unwrap_or(tool.feed);
            }
            for (x, y) in corners {
                b.feed_cut(x, y, z)?
            }
        }
        b.feed = tool.feed;
        b.retract()?;
    }
    Ok(())
}
