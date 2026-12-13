//! Conservative top-side, three-axis machining of closed triangle meshes.
use crate::{
    cam::Point3,
    contact::Scan,
    import::Part,
    model::{Operation, Project, Strategy},
    tool_library::ToolKind,
};

const SAFETY: f64 = 0.0002;

pub(crate) fn defaults(op: &mut Operation) {
    op.settings.surface_step = Some(0.5);
    match op.strategy {
        Strategy::SurfaceRough => op.settings.axial_allowance = 0.3_f64.min(op.depth * 0.1),
        Strategy::WaterlineFinish => op.settings.surface_step = Some(0.2),
        _ => op.settings.step_over_percent = Some(12.5),
    }
}

/// Size the blank and create a linked roughing/finishing pair. Geometry and cutting
/// checks run on a clone, so failure leaves the caller's job untouched.
pub fn from_stock(
    project: &Project,
    options: &crate::machining::PlanOptions,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<crate::machining::Plan, String> {
    use crate::process::Process;
    if project.process != Process::Milling {
        return Err("3D stock planning requires Milling".into());
    }
    if !project.operations.is_empty() && !options.replace_operations {
        return Err("Select Replace existing operations before rebuilding this job".into());
    }
    for v in [options.xy_margin, options.top_allowance, options.backing] {
        if !v.is_finite() || !(0.0..=10000.0).contains(&v) {
            return Err("Blank allowances must be between 0 and 10,000 mm".into());
        }
    }
    let mut result = project.clone();
    result.ensure_tool_library();
    let tool = result
        .library_tool(None)?
        .ok_or("Choose a library end mill")?;
    if !matches!(tool.kind, ToolKind::FlatEndMill | ToolKind::BallEndMill) || !tool.center_cutting {
        return Err("3D stock planning requires a center-cutting flat or ball end mill".into());
    }
    let id = tool.id;
    let preset = result.active_preset.unwrap_or(tool.default_preset);
    if options.fit_stock {
        crate::blank::fit(
            &mut result,
            options.xy_margin,
            options.top_allowance,
            options.backing,
        )?;
    }
    let part = result.part.as_ref().ok_or("Import a target model first")?;
    crate::blank::contains_part(&result.stock, part)?;
    let bounds = part.bounds();
    let report = crate::features::recognize_with_cancel(part, cancel)?;
    let mut operations = Vec::new();
    if !options.surface_finish.is_surface_finish() {
        return Err("Choose a 3D finishing strategy".into());
    }
    for strategy in [Strategy::SurfaceRough, options.surface_finish] {
        let mut op = Operation {
            strategy,
            name: strategy.label().into(),
            x: 0.0,
            y: 0.0,
            width: result.stock.width,
            height: result.stock.height,
            depth: -bounds.min[2],
            tool_id: Some(id),
            preset_id: Some(preset),
            ..Operation::default()
        };
        defaults(&mut op);
        if strategy.is_surface_finish() {
            op.settings.surface_angle = options.surface_angle;
        }
        crate::machining::link(&mut op, part);
        operations.push(op);
    }
    result.operations = operations;
    crate::cam::generate_with_cancel(&result, cancel)?;
    Ok(crate::machining::Plan{project:result,report,notes:vec![
        "Three-axis upper-surface machining: undercuts and inaccessible material remain for another setup.".into(),
        format!("{} follows the cutter envelope. Review residual stock and tool reach before cutting.", options.surface_finish.label()),
        "Constant-Z offset roughing clears successive depth layers and links connected regions at cutting depth. Separate regions retract. Entry/link cuts can use full tool width; this is conventional offset clearing, without a constant-engagement guarantee.".into(),
        "Backing remains attached and needs a second setup. Stock preview is sampled material removal, not exact solid or machine-kinematics verification.".into(),
    ]})
}
pub(crate) struct Field {
    contact: crate::contact::Contact,
    bottom: f64,
}
pub(crate) struct Budget<'a>(usize, &'a std::sync::atomic::AtomicBool);
impl<'a> Budget<'a> {
    pub(crate) fn new(cancel: &'a std::sync::atomic::AtomicBool) -> Self {
        Self(50_000_000, cancel)
    }
    pub(crate) fn tick(&mut self) -> Result<(), String> {
        if self.1.load(std::sync::atomic::Ordering::Relaxed) {
            return Err("3D machining cancelled".into());
        }
        self.0 = self
            .0
            .checked_sub(1)
            .ok_or("3D surface work limit exceeded; use a coarser roughing grid, relax finishing sampling/contact tolerance, or split the job")?;
        Ok(())
    }
}
pub(crate) fn clip(poly: Vec<[f64; 3]>, axis: usize, bound: f64, greater: bool) -> Vec<[f64; 3]> {
    let mut out = Vec::new();
    if poly.is_empty() {
        return out;
    }
    let mut a = *poly.last().unwrap();
    for b in poly {
        let inside = |p: [f64; 3]| {
            if greater {
                p[axis] >= bound
            } else {
                p[axis] <= bound
            }
        };
        if inside(a) != inside(b) {
            let t = (bound - a[axis]) / (b[axis] - a[axis]);
            out.push(std::array::from_fn(|i| a[i] + t * (b[i] - a[i])));
        }
        if inside(b) {
            out.push(b);
        }
        a = b;
    }
    out
}
pub(crate) fn validate(project: &Project, index: usize) -> Result<(), String> {
    let op = &project.operations[index];
    let part = project
        .part
        .as_ref()
        .ok_or("3D machining requires an imported closed model")?;
    if op.model_link.is_none() {
        return Err(
            "3D operations must be linked to their target model; add a new 3D operation".into(),
        );
    }
    if project.library_tool(Some(op))?.is_none() {
        return Err("3D machining requires a library flat or ball end mill".into());
    }
    if op.x.abs() > 1e-7
        || op.y.abs() > 1e-7
        || (op.width - project.stock.width).abs() > 1e-7
        || (op.height - project.stock.height).abs() > 1e-7
    {
        return Err(
            "3D machining currently covers the whole blank; use X/Y 0 and stock width/height"
                .into(),
        );
    }
    let bounds = part.bounds();
    if bounds.min[0] < -1e-7
        || bounds.min[1] < -1e-7
        || bounds.max[0] > project.stock.width + 1e-7
        || bounds.max[1] > project.stock.height + 1e-7
        || bounds.max[2] > 1e-7
        || bounds.min[2] < -project.stock.thickness - 1e-7
    {
        return Err("The complete target model must fit inside the stock, below Z=0".into());
    }
    if op.settings.spring_passes > 0 || op.settings.finish_feed.is_some() {
        return Err("3D strategies use their cutting feed; contour spring passes and finish-feed overrides are unsupported".into());
    }
    if op.settings.surface_angle.is_some()
        && matches!(
            op.strategy,
            Strategy::SurfaceRough | Strategy::WaterlineFinish
        )
    {
        return Err("Pass angle applies only to parallel, crosshatch and radial finishing".into());
    }
    if op.strategy.is_surface_finish()
        && !project.operations[..index].iter().any(|r| {
            r.enabled
                && r.strategy == Strategy::SurfaceRough
                && r.depth >= op.depth
                && r.settings.axial_allowance
                    <= project.operation_tool(op).map_or(0.0, |t| t.step_down)
                && r.settings.radial_allowance
                    <= project.operation_tool(op).map_or(0.0, |t| t.diameter * 0.5)
        })
    {
        return Err("3D finishing requires an earlier enabled 3D roughing operation covering this depth, with finishing stock within the finish tool's step-down and radius".into());
    }
    Ok(())
}
/// Line spacing is measured perpendicular to each family. For radial passes
/// bound the arc spacing at the furthest reachable contact, not at the hub.
fn scans(project: &Project, op: &Operation, spacing: f64, reach: f64) -> Result<Vec<Scan>, String> {
    use std::f64::consts::PI;
    // Keep exact quarter turns exact. A tiny residual component can add
    // an entire pass when the blank width is a multiple of the stepover.
    let degrees = op.settings.surface_angle.unwrap_or(0.).rem_euclid(360.);
    let (sin, cos) = match degrees {
        0. | 360. => (0., 1.),
        90. => (1., 0.),
        180. => (0., -1.),
        270. => (-1., 0.),
        _ => degrees.to_radians().sin_cos(),
    };
    let limit = "3D finishing exceeds 10,000 rows; increase stepover or split the job";
    let mut scans = Vec::new();
    if op.strategy == Strategy::RadialFinish {
        let bounds = project
            .part
            .as_ref()
            .ok_or("Radial finishing needs a model")?
            .bounds();
        let [x, y] = [0, 1].map(|i| (bounds.min[i] + bounds.max[i]) * 0.5);
        let radius = (bounds.max[0] - x).hypot(bounds.max[1] - y) + reach;
        let count = (PI * radius / spacing).ceil().max(2.) as usize;
        if count > 10_000 {
            return Err(limit.into());
        }
        for i in 0..count {
            let (u, v) = (PI * i as f64 / count as f64).sin_cos();
            let (s, c) = (sin * v + cos * u, cos * v - sin * u);
            scans.push(Scan {
                c,
                s,
                y: c * y - s * x,
            });
        }
    } else {
        let families = if op.strategy == Strategy::CrossFinish {
            2
        } else {
            1
        };
        for k in 0..families {
            let (s, c) = if k == 0 { (sin, cos) } else { (cos, -sin) };
            let a = -s * project.stock.width;
            let b = c * project.stock.height;
            let low = a.min(0.) + b.min(0.);
            let width = a.abs() + b.abs();
            let count = (width / spacing).ceil().max(1.) as usize;
            if count >= 10_000 - scans.len() {
                return Err(limit.into());
            }
            for row in 0..=count {
                scans.push(Scan {
                    c,
                    s,
                    y: low + width * row as f64 / count as f64,
                });
            }
        }
    }
    Ok(scans)
}

/// Clip the run-off to the expanded work rectangle. The fallback plunge is
/// beyond a stock edge by at least the cutter radius even for oblique rows.
fn runout(scan: Scan, op: &Operation, margin: f64) -> Option<[f64; 2]> {
    let origin = scan.at(0., 0.);
    let mut low = f64::NEG_INFINITY;
    let mut high = f64::INFINITY;
    for (p, d, end) in [(origin.x, scan.c, op.width), (origin.y, scan.s, op.height)] {
        if d.abs() < 1e-14 {
            if p < -margin || p > end + margin {
                return None;
            }
            continue;
        }
        let a = (-margin - p) / d;
        let b = (end + margin - p) / d;
        low = low.max(a.min(b));
        high = high.min(a.max(b));
    }
    (high > low).then_some([low, high])
}
impl Field {
    pub(crate) fn finishing(
        part: &Part,
        project: &Project,
        budget: &mut Budget,
    ) -> Result<Self, String> {
        crate::features::validate_closed(part, budget.1)?;
        crate::blank::contains_part(&project.stock, part)?;
        Ok(Self {
            contact: crate::contact::Contact::build(part, budget)?,
            bottom: -project.stock.thickness,
        })
    }
    pub(crate) fn height(
        &self,
        segment: [f64; 2],
        scan: Scan,
        r: f64,
        ball: bool,
        op: &Operation,
        budget: &mut Budget,
    ) -> Result<f64, String> {
        Ok(self.contact.height(
            segment,
            scan,
            r,
            ball,
            op.settings.radial_allowance + SAFETY,
            op.settings.surface_step.unwrap_or(0.5),
            op.settings.path_tolerance.unwrap_or(0.01),
            self.bottom.max(-op.depth),
            budget,
        )? + op.settings.axial_allowance
            + SAFETY)
    }

    fn waterlines(
        &self,
        project: &Project,
        op: &Operation,
        budget: &mut Budget<'_>,
        mut entry_is_safe: impl FnMut(Point3) -> bool,
    ) -> Result<Vec<Vec<Point3>>, String> {
        let tool = project.operation_tool(op)?;
        let ball = project
            .library_tool(Some(op))?
            .is_some_and(|t| t.kind == ToolKind::BallEndMill);
        let contact = &self.contact;
        let top = project
            .part
            .as_ref()
            .ok_or("Waterline needs a model")?
            .bounds()
            .max[2];
        let pitch = op.settings.surface_step.unwrap_or(0.2).min(tool.step_down);
        let depth = top + op.depth;
        let count = (depth / pitch).ceil() as usize;
        if count == 0 || count > 2000 {
            return Err(
                "Waterline requires 1–2,000 levels. Check model depth and layer spacing.".into(),
            );
        }
        let mut rows = Vec::new();
        let mut spans = 0;
        for layer in 1..=count {
            let z =
                top - depth * layer as f64 / count as f64 + op.settings.axial_allowance + SAFETY;
            if z >= op.settings.clearance.unwrap_or(project.clearance) {
                return Err("Waterline reaches clearance. Increase clearance.".into());
            }
            for mut ring in crate::exterior::waterline(
                contact.triangles(),
                op,
                z,
                tool.diameter / 2.,
                ball,
                budget,
            )? {
                spans += ring.len();
                if spans > 100_000 {
                    return Err(
                        "Waterline exceeds 100,000 spans. Increase layer spacing or split the job."
                            .into(),
                    );
                }
                // Probe a bounded set of candidates around the loop. If no
                // plunge is certified the caller ramps along the same contour.
                let stride = ring.len().div_ceil(16);
                if let Some(i) = (0..ring.len())
                    .step_by(stride)
                    .find(|&i| entry_is_safe(ring[i]))
                {
                    ring.rotate_left(i);
                }
                ring.push(ring[0]);
                rows.push(ring);
            }
        }
        if rows.is_empty() {
            return Err("No reachable waterline contours".into());
        }
        Ok(rows)
    }

    pub(crate) fn rows(
        &self,
        project: &Project,
        op: &Operation,
        budget: &mut Budget<'_>,
        mut entry_is_safe: impl FnMut(Point3) -> bool,
    ) -> Result<Vec<Vec<Point3>>, String> {
        if op.strategy == Strategy::WaterlineFinish {
            return self.waterlines(project, op, budget, entry_is_safe);
        }
        let tool = project.operation_tool(op)?;
        let ball = project
            .library_tool(Some(op))?
            .is_some_and(|t| t.kind == ToolKind::BallEndMill);
        let r = tool.diameter * 0.5;
        let spacing = tool.diameter * tool.step_over.min(0.5);
        let step = op.settings.surface_step.unwrap_or(0.5);
        let tolerance = op.settings.path_tolerance.unwrap_or(0.01);
        let mut samples = 0usize;
        let mut rows = Vec::new();
        // Include run-off beyond contact for an entry outside the model.
        // Outward rounding protects contact near the ends of a posted row.
        let reach = r + op.settings.radial_allowance + SAFETY + 0.5;
        let contact = &self.contact;
        for (row, scan) in scans(project, op, spacing, reach)?.into_iter().enumerate() {
            budget.tick()?;
            let Some(full) = runout(scan, op, r + 0.5) else {
                continue;
            };
            let mut intervals = contact.row_intervals(scan, reach, budget)?;
            if intervals.is_empty() {
                continue;
            }
            let reverse = op.settings.raster == crate::operation::Raster::NegativeX
                || (op.settings.raster == crate::operation::Raster::Bidirectional && row % 2 == 1);
            // Stay within the existing boundary for stock-edge approaches.
            for [a, b] in &mut intervals {
                *a = a.max(full[0]);
                *b = b.min(full[1]);
            }
            intervals.retain(|[a, b]| b - a > 1e-9);
            if reverse {
                intervals.reverse();
            }
            let entry = usize::from(reverse);
            let exit = 1 - entry;
            let direction = if reverse { 1. } else { -1. };
            let probe_step = (r / 2.).clamp(0.5, 2.);
            let mut routes: Vec<[f64; 2]> = Vec::with_capacity(intervals.len());
            for mut interval in intervals {
                let lead_limit = routes.last().map_or(full[entry], |previous| previous[exit]);
                let mut start = None;
                for sample in 0..=6 {
                    let candidate = interval[entry] + direction * f64::from(sample) * probe_step;
                    if (candidate - lead_limit) * direction >= 0. {
                        break;
                    }
                    let z = self.height([candidate, candidate], scan, r, ball, op, budget)?;
                    if entry_is_safe(scan.at(candidate, z)) {
                        start = Some(candidate);
                        break;
                    }
                }
                if let Some(start) = start {
                    interval[entry] = start;
                } else if let Some(previous) = routes.last_mut() {
                    // Carry the established entry through the gap when a
                    // second short entry cannot be proven at the cut depth.
                    previous[exit] = interval[exit];
                    continue;
                } else {
                    interval[entry] = full[entry];
                }
                routes.push(interval);
            }
            let [left, right] = full;
            let first = self.height([left, left], scan, r, ball, op, budget)?;
            let last = self.height([right, right], scan, r, ball, op, budget)?;
            for [start, end] in routes {
                // Keep the original subdivision phase so trimming does not
                // shift sampling near the model.
                let mut stack = vec![(left, right, first, last)];
                let mut spans = Vec::new();
                while let Some((a, b, ha, hb)) = stack.pop() {
                    budget.tick()?;
                    if b <= start || a >= end {
                        continue;
                    }
                    let h = self.height([a, b], scan, r, ball, op, budget)?;
                    if b - a <= step || h - ha.min(hb) <= tolerance {
                        samples += 1;
                        if samples > 100_000 {
                            return Err("3D finishing exceeds 100,000 adaptive spans; relax surface sampling/contact tolerance or split the job".into());
                        }
                        spans.push((a.max(start), b.min(end), h));
                    } else {
                        let mid = (a + b) / 2.;
                        let hm = self.height([mid, mid], scan, r, ball, op, budget)?;
                        stack.push((mid, b, hm, hb));
                        stack.push((a, mid, ha, hm));
                    }
                }
                let mut points: Vec<Point3> = Vec::new();
                for (i, &(a, _, h)) in spans.iter().enumerate() {
                    let z = h.max(if i > 0 { spans[i - 1].2 } else { h });
                    // Coalesce identical-height spans into a single linear
                    // move with the same continuous cutter sweep.
                    if points.len() >= 2
                        && points[points.len() - 1].z == z
                        && points[points.len() - 2].z == z
                    {
                        points.pop();
                    }
                    points.push(scan.at(a, z));
                }
                let z = spans.last().unwrap().2;
                let last = points.len() - 1;
                if last > 0 && points[last].z == z && points[last - 1].z == z {
                    points.pop();
                }
                points.push(scan.at(end, z));
                if points
                    .iter()
                    .any(|p| p.z >= op.settings.clearance.unwrap_or(project.clearance))
                {
                    return Err("3D contact height reaches clearance; increase clearance".into());
                }
                if reverse {
                    points.reverse();
                }
                rows.push(points);
            }
        }
        if rows.is_empty() {
            return Err("No reachable finishing passes".into());
        }
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_limit_includes_both_boundary_rows_and_both_families() {
        let mut p = Project::default();
        p.stock.height = 4999.;
        p.stock.width = 4999.;
        let op = Operation {
            strategy: Strategy::CrossFinish,
            ..Operation::default()
        };
        assert_eq!(scans(&p, &op, 1., 0.).unwrap().len(), 10_000);
        p.stock.width += 1.;
        assert!(scans(&p, &op, 1., 0.).is_err());
    }
}
