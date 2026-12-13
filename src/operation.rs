//! Effective operation-specific machining settings; defaults preserve older jobs.
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Raster {
    #[default]
    Bidirectional,
    PositiveX,
    NegativeX,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    #[default]
    Counterclockwise,
    Clockwise,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PocketPattern {
    #[default]
    Raster,
    Offset,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Entry {
    #[default]
    Plunge,
    Ramp,
    Helix,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MillingMode {
    Optimized,
    Climb,
    Conventional,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClearingBoundary {
    Stock,
    Selected,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RapidLift {
    Automatic,
    Setup,
}

pub(crate) fn chamfer_tip_depth(
    project: &crate::model::Project,
    op: &crate::model::Operation,
) -> Result<f64, String> {
    if op.strategy != crate::model::Strategy::Chamfer || !op.settings.chamfer_auto_depth {
        return Ok(op.depth);
    }
    let tool = project
        .library_tool(Some(op))?
        .filter(|t| t.kind == crate::tool_library::ToolKind::ChamferMill)
        .ok_or("Choose a chamfer mill to calculate tip depth")?;
    let width = op
        .settings
        .chamfer_width
        .ok_or("Select a chamfer face to measure its width")?;
    let angle = op
        .settings
        .chamfer_angle
        .ok_or("Select a chamfer face to measure its angle")?;
    let taper = (tool.dimension("included_angle").to_radians() / 2.).tan();
    if (tool.dimension("included_angle") - (180. - 2. * angle)).abs() > 0.5 {
        return Err("Choose a chamfer mill matching the measured chamfer angle".into());
    }
    let available = (tool.dimension("diameter") - tool.dimension("tip_diameter")) / 2. - width;
    if available < -1e-8 {
        return Err(
            "The selected chamfer mill's cone is too small for the measured chamfer".into(),
        );
    }
    if op.settings.axial_allowance != 0. {
        return Err("Set axial stock to leave to zero to match the modeled chamfer".into());
    }
    Ok((width + 0.1_f64.min(available.max(0.) / taper) * taper) / taper)
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    #[serde(skip)]
    pub optimize_entry: bool,
    #[serde(skip)]
    pub optimize_links: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stock_clearance: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rapid_lift: Option<RapidLift>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ramp_angle: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ramp_feed: Option<f64>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub chamfer_auto_depth: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clearing_boundary: Option<ClearingBoundary>,
    /// For outside clearing, the selected face sets Z without retaining its footprint.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub outside_floor: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub rest_machining: bool,
    pub height_offset: Option<f64>,
    pub milling_mode: Option<MillingMode>,
    pub islands: Vec<Vec<[f64; 3]>>,
    pub chamfer_angle: Option<f64>,
    pub machining_face: Option<usize>,
    pub pocket_pattern: PocketPattern,
    pub entry: Entry,
    /// Tool-center or contour-boundary chain in work coordinates; depth is subtracted from Z.
    pub path: Vec<[f64; 3]>,
    pub closed: bool,
    pub chamfer_width: Option<f64>,
    pub trace_offset: bool,
    pub precleared: bool,
    pub outside: bool,
    pub pitch: Option<f64>,
    pub thread_depth: Option<f64>,
    pub taper_angle: Option<f64>,
    pub start_depth: Option<f64>,
    pub surface_step: Option<f64>,
    /// First pass direction in degrees counterclockwise from work X.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surface_angle: Option<f64>,
    pub path_tolerance: Option<f64>,
    pub feed: Option<f64>,
    pub plunge: Option<f64>,
    pub spindle_rpm: Option<u32>,
    pub step_down: Option<f64>,
    pub peck_clearance: Option<f64>,
    pub step_over_percent: Option<f64>,
    pub clearance: Option<f64>,
    pub retract: Option<f64>,
    pub radial_allowance: f64,
    pub axial_allowance: f64,
    pub spring_passes: u32,
    pub finish_feed: Option<f64>,
    pub raster: Raster,
    pub direction: Direction,
}
impl Settings {
    pub fn validate(&self) -> Result<(), String> {
        if self
            .stock_clearance
            .is_some_and(|g| !g.is_finite() || !(0.05..=1000.).contains(&g))
        {
            return Err("Stock clearance gap must be between 0.05 and 1000 mm".into());
        }
        if self
            .height_offset
            .is_some_and(|v| !v.is_finite() || v.abs() > 10000.)
            || self
                .chamfer_angle
                .is_some_and(|v| !v.is_finite() || v <= 0. || v >= 90.)
        {
            return Err("Invalid height offset or chamfer angle".into());
        }
        if self.islands.iter().map(Vec::len).sum::<usize>() > 10000
            || self
                .islands
                .iter()
                .flatten()
                .flatten()
                .any(|v| !v.is_finite() || v.abs() > 100000.)
        {
            return Err("Invalid face island boundaries".into());
        }
        if self.path.len() > 10000
            || self
                .path
                .iter()
                .flatten()
                .any(|v| !v.is_finite() || v.abs() > 100000.)
        {
            return Err("A contour needs at most 10,000 finite work-coordinate points".into());
        }
        for (name, value, min, max) in [
            ("Surface angle", self.surface_angle, -360., 360.),
            ("Ramp angle", self.ramp_angle, 0.001, 3.),
            ("Ramp feed", self.ramp_feed, 0.001, 100000.),
            ("Chamfer width", self.chamfer_width, 0.001, 100.),
            ("Pitch", self.pitch, 0.01, 100.),
            ("Thread depth", self.thread_depth, 0.001, 100.),
            ("Taper angle", self.taper_angle, -45., 45.),
        ] {
            if value.is_some_and(|v| !v.is_finite() || v < min || v > max) {
                return Err(format!("{name} is outside its supported range"));
            }
        }
        if self
            .start_depth
            .is_some_and(|v| !v.is_finite() || !(0.0..=10000.).contains(&v))
        {
            return Err(
                "Operation top depth must be between 0 and 10,000 mm below stock top".into(),
            );
        }
        if self
            .surface_step
            .is_some_and(|v| !v.is_finite() || !(0.005..=5.0).contains(&v))
        {
            return Err("Toolpath grid step must be between 0.005 and 5 mm".into());
        }
        if self
            .path_tolerance
            .is_some_and(|v| !v.is_finite() || !(0.001..=1.0).contains(&v))
        {
            return Err("Path chord tolerance must be between 0.001 and 1 mm".into());
        }
        for (name, v, max) in [
            ("Cut feed", self.feed, 1e6),
            ("Plunge feed", self.plunge, 1e6),
            ("Stepdown / peck", self.step_down, 10000.0),
            ("Peck re-entry clearance", self.peck_clearance, 10000.0),
            ("Stepover percent", self.step_over_percent, 100.0),
            ("Clearance", self.clearance, 10000.0),
            ("Retract", self.retract, 10000.0),
            ("Finish feed", self.finish_feed, 1e6),
        ] {
            if v.is_some_and(|v| !v.is_finite() || v < 0.001 || v > max) {
                return Err(format!("{name} override is outside its supported range"));
            }
        }
        if self.spindle_rpm.is_some_and(|v| v == 0 || v > 1_000_000) || self.spring_passes > 20 {
            return Err("Invalid spindle override or spring-pass count".into());
        }
        if [self.radial_allowance, self.axial_allowance]
            .iter()
            .any(|v| !v.is_finite() || *v < 0.0 || *v > 10000.0)
        {
            return Err("Stock allowances must be finite and nonnegative".into());
        }
        Ok(())
    }
}

/// Resolve geometric traversal from feed mode and spindle rotation in one place.
/// Grid clearing outer boundaries are internal; their island loops reverse winding.
pub fn clockwise_for(
    op: &crate::model::Operation,
    mode: MillingMode,
    spindle_clockwise: bool,
) -> bool {
    use crate::model::Strategy;
    let climb = mode != MillingMode::Conventional;
    if op.has_chain() && !op.settings.closed {
        let right = if op.model_link.is_some() {
            op.settings.outside
        } else {
            match op.strategy {
                Strategy::OutsideProfile => true,
                Strategy::InsideProfile => false,
                _ => op.settings.outside,
            }
        };
        return (climb == spindle_clockwise) == right;
    }
    let internal = matches!(
        op.strategy,
        Strategy::Pocket
            | Strategy::CircularPocket
            | Strategy::InsideProfile
            | Strategy::AreaRough
            | Strategy::SmoothRough
            | Strategy::SurfaceRough
    ) || (op.strategy == Strategy::StockRough && op.has_chain())
        || (op.strategy.is_round() && !op.settings.outside)
        || (op.strategy == Strategy::Chamfer && !op.settings.outside);
    internal != (climb == spindle_clockwise)
}
pub fn inferred_milling_mode(op: &crate::model::Operation, spindle_clockwise: bool) -> MillingMode {
    if clockwise_for(op, MillingMode::Climb, spindle_clockwise)
        == (op.settings.direction == Direction::Clockwise)
    {
        MillingMode::Climb
    } else {
        MillingMode::Conventional
    }
}
