//! UI-independent application commands. Native tools and browser adapters share validation.
use crate::{cam, model::Project, post, stock};
use serde_json::{json, Value};
use std::sync::atomic::AtomicBool;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Generate,
    Review,
    Issues,
    Recognize,
    Export,
    Simulate,
    PlanStock,
    PlanSurface,
}
impl std::str::FromStr for Command {
    type Err = String;
    fn from_str(id: &str) -> Result<Self, Self::Err> {
        match id {
            "recognize" => Ok(Self::Recognize),
            "generate" => Ok(Self::Generate),
            "review" => Ok(Self::Review),
            "issues" => Ok(Self::Issues),
            "export" => Ok(Self::Export),
            "simulate" => Ok(Self::Simulate),
            "plan" => Ok(Self::PlanStock),
            "surface" => Ok(Self::PlanSurface),
            _ => Err(format!("Unknown application command: {id}")),
        }
    }
}
pub fn execute(data: &str, action: Command) -> Result<Value, String> {
    let p = Project::from_json(data.as_bytes())?;
    execute_project(&p, action)
}
pub fn execute_project(p: &Project, action: Command) -> Result<Value, String> {
    if action == Command::Issues {
        return Ok(json!(crate::issues::setup(p)));
    }
    if action == Command::Review {
        let (preview, issues) = review_preview(p);
        let mut value = preview.as_ref().map_or_else(
            || json!({"moves":[], "seconds":0, "cut":0}),
            |p| path_value(&p.path),
        );
        value["issues"] = json!(issues);
        return Ok(value);
    }
    cam::validate_setup(p)?;
    match action {
        Command::Issues | Command::Review => unreachable!(),
        Command::Recognize => Ok(json!(crate::features::recognize_project(p)?)),
        Command::Generate => {
            let path = post::playback_path(p, post::checked_geometry_path(p)?)?;
            Ok(path_value(&path))
        }
        Command::Export => Ok(json!(post::gcode(p)?)),
        Command::Simulate => simulate_project(p, 1.0, 96),
        Command::PlanStock | Command::PlanSurface => {
            let plan = plan_project(p, action, &Default::default())?;
            Ok(json!(plan.project))
        }
    }
}
/// Return a drawable preview even when the calculated route fails preflight.
pub(crate) fn review_preview(
    project: &Project,
) -> (Option<PlaybackPreview>, Vec<crate::issues::Issue>) {
    let geometry = match cam::inspection_geometry(project) {
        Ok(path) => path,
        Err((error, operation)) => {
            let mut issues = crate::issues::setup(project);
            let failure = crate::issues::describe(project, error, operation);
            if !issues.iter().any(|issue| issue.id == failure.id) {
                issues.push(failure);
            }
            return (None, issues);
        }
    };
    let (path, extra) = match post::inspection_playback(project, geometry.clone()) {
        Ok(path) => (path, None),
        Err(error) => (
            geometry,
            Some(crate::issues::describe(project, error, None)),
        ),
    };
    let mut issues = crate::issues::path(project, &path);
    issues.extend(crate::issues::advisories(project));
    if let Some(extra) = extra {
        if !issues.iter().any(|i| i.id == extra.id) {
            issues.push(extra);
        }
    }
    (
        Some(PlaybackPreview {
            path,
            frame: std::cell::RefCell::new(None),
        }),
        issues,
    )
}

/// Shared estimated-time timeline for tool display and stock playback.
pub fn path_value(path: &cam::Toolpath) -> Value {
    let mut elapsed = 0.;
    let moves:Vec<_>=path.moves.iter().map(|m|{
        let start=elapsed;
        elapsed+=m.seconds();
        json!({"from":[m.from.x,m.from.y,m.from.z],"to":[m.to.x,m.to.y,m.to.z],"rapid":matches!(m.motion,cam::Motion::Rapid|cam::Motion::ToolChange{..}),"tool_change":matches!(m.motion,cam::Motion::ToolChange{..}),"change_position_known":if let cam::Motion::ToolChange{route_known,..}=m.motion {Some(route_known)} else {None},"operation":m.operation,"start_seconds":start,"end_seconds":elapsed})
    }).collect();
    json!({"moves":moves,"seconds":path.estimated_seconds,"cut":path.cut_length,"analytical_arcs":path.arcs.len()})
}
/// A bounded path cache owned by an editing adapter; discard after every edit.
/// Geometry, cutter footprints and partial-move removal remain in the shared core.
pub struct PlaybackPreview {
    pub path: cam::Toolpath,
    frame: std::cell::RefCell<Option<FrameCache>>,
}
struct FrameCache {
    grid: stock::Grid,
    resolution: usize,
    epoch: u32,
    conservative: bool,
    triangles: Vec<usize>,
}
pub struct StockFrame {
    pub metadata: Value,
    pub vertices: Vec<f32>,
}
impl PlaybackPreview {
    pub fn new(project: &Project) -> Result<Self, String> {
        Ok(Self {
            path: post::playback_path(project, post::checked_geometry_path(project)?)?,
            frame: std::cell::RefCell::new(None),
        })
    }
    pub fn frame(
        &self,
        project: &Project,
        progress: f64,
        resolution: usize,
        epoch: u32,
        limit: u64,
    ) -> Result<StockFrame, String> {
        self.frame_mode(project, progress, resolution, epoch, limit, false)
    }
    #[allow(clippy::too_many_arguments)]
    pub fn frame_mode(
        &self,
        project: &Project,
        progress: f64,
        resolution: usize,
        epoch: u32,
        limit: u64,
        conservative: bool,
    ) -> Result<StockFrame, String> {
        if ![50_000_000, 100_000_000, 200_000_000].contains(&limit) {
            return Err("Choose a supported simulation calculation budget".into());
        }
        let mut cache = self.frame.borrow_mut().take();
        let reset = cache.as_ref().is_none_or(|c| {
            c.epoch != epoch
                || c.resolution != resolution
                || c.conservative != conservative
                || progress < c.grid.progress
        });
        if reset {
            cache = Some(FrameCache {
                grid: stock::Grid::new_mode(project, resolution, conservative)?,
                resolution,
                epoch,
                conservative,
                triangles: vec![0; resolution.div_ceil(8)],
            });
        }
        let mut state = cache.unwrap();
        let cancel = AtomicBool::new(false);
        state.grid.advance(&self.path, progress, limit, &cancel)?;
        let grid = &mut state.grid;
        let mut vertices = Vec::<f32>::new();
        let mut patches = Vec::new();
        for strip in 0..grid.ny.div_ceil(8) {
            let rows = strip * 8..((strip + 1) * 8).min(grid.ny);
            if !grid.dirty[rows.clone()].iter().any(|v| *v) {
                continue;
            }
            let max = if resolution <= 192 {
                100_000
            } else {
                2_000_000
            };
            let mesh = grid.mesh_rows(rows.clone(), max, &cancel)?;
            let surface_roles = grid.surface_roles(&mesh);
            state.triangles[strip] = mesh.triangles.len();
            if state.triangles.iter().sum::<usize>() > max {
                return Err("Stock preview surface exceeds its triangle budget".into());
            }
            let offset = vertices.len();
            for t in &mesh.triangles {
                let p = t.map(|i| mesh.vertices[i as usize]);
                let raw = crate::import::normal(p);
                let length = raw.iter().map(|v| v * v).sum::<f64>().sqrt().max(1e-20);
                let n = raw.map(|v| (v / length) as f32);
                for point in p {
                    vertices.extend(point.map(|v| v as f32));
                    vertices.extend(n);
                }
            }
            patches.push(json!({"strip":strip,"offset":offset,"length":vertices.len()-offset,"surface_roles":surface_roles}));
            grid.dirty[rows].fill(false);
        }
        let (removed, remaining) = grid.volumes();
        let metadata = json!({"reset":reset,"epoch":epoch,"resolution":resolution,"patches":patches,"evaluations":grid.evaluations,"visited_cells":grid.visited,"summary":{"resolution":[grid.nx,grid.ny],"cell_size":[grid.dx,grid.dy],"progress":progress,"conservative":grid.conservative,"remaining_upper_bound_mm3":grid.remaining_bound(),"removed_volume_mm3":removed,"remaining_volume_mm3":remaining}});
        *self.frame.borrow_mut() = Some(state);
        Ok(StockFrame { metadata, vertices })
    }
    pub fn snapshot(
        &self,
        project: &Project,
        progress: f64,
        resolution: usize,
    ) -> Result<Value, String> {
        let sim = stock::preview(
            project,
            &self.path,
            progress,
            resolution,
            &AtomicBool::new(false),
        )?;
        Ok(
            json!({"summary":sim.summary,"heights":sim.heights,"mesh":sim.geometry.mesh,"surface_roles":sim.surface_roles}),
        )
    }
}
/// Defaults for an operation settings draft; committing still validates the job.
pub fn operation_template(
    p: &Project,
    strategy: crate::model::Strategy,
) -> crate::model::Operation {
    use crate::model::{Operation, Strategy};
    let s = &p.stock;
    let mut op = Operation {
        strategy,
        name: strategy.label().into(),
        tool_id: p.active_tool,
        preset_id: p.active_preset,
        x: s.width * 0.25,
        y: s.height * 0.25,
        width: s.width * 0.5,
        height: s.height * 0.5,
        depth: s.thickness.min(3.),
        ..Operation::default()
    };
    op.settings.milling_mode = (p.process == crate::process::Process::Milling)
        .then_some(crate::operation::MillingMode::Optimized);
    match strategy {
        Strategy::Drill
        | Strategy::DrillOnce
        | Strategy::CircularPocket
        | Strategy::Bore
        | Strategy::Circular
        | Strategy::Thread => {
            op.x = s.width / 2.;
            op.y = s.height / 2.;
            op.width = s.width.min(s.height) * 0.5;
            op.height = op.width;
        }
        s_kind if s_kind == Strategy::Facing || s_kind.is_surface() => {
            op.x = 0.;
            op.y = 0.;
            op.width = s.width;
            op.height = s.height;
            if strategy == Strategy::Facing {
                if let Some(part) = &p.part {
                    op.depth = -part.bounds().max[2];
                    op.settings.machining_face = p.setup_face;
                    crate::machining::link(&mut op, part);
                }
            }
            if strategy.is_surface() {
                op.depth = p
                    .part
                    .as_ref()
                    .map_or(s.thickness, |part| -part.bounds().min[2]);
                crate::surface::defaults(&mut op);
                if let Some(part) = &p.part {
                    crate::machining::link(&mut op, part)
                }
            }
        }
        Strategy::StockRough => {
            if let Some(part) = &p.part {
                let b = part.bounds();
                op.x = b.min[0];
                op.y = b.min[1];
                op.width = b.max[0] - b.min[0];
                op.height = b.max[1] - b.min[1];
                op.depth = -b.min[2];
                crate::machining::link(&mut op, part);
            }
        }
        Strategy::AreaRough => {
            op.settings.height_offset = Some(0.);
        }
        Strategy::SurfaceSmooth => {
            op.depth = 0.;
            op.settings.height_offset = Some(0.);
        }
        Strategy::Slot | Strategy::Trace | Strategy::Engrave | Strategy::Chamfer => {
            op.x = s.width * 0.25;
            op.y = s.height * 0.5;
            op.width = s.width * 0.5;
            op.height = p
                .library_tool(None)
                .ok()
                .flatten()
                .map_or(p.tool.diameter, |t| t.dimension("diameter"));
            op.depth = 1.;
        }
        Strategy::SmoothRough => {
            op.settings.step_over_percent = Some(20.);
        }
        _ => {}
    }
    if strategy == Strategy::Thread {
        op.settings.direction = crate::operation::Direction::Clockwise;
        op.settings.pitch = None;
        op.settings.thread_depth = Some(0.3);
    }
    if !strategy.is_surface()
        && !matches!(strategy, Strategy::SurfaceSmooth | Strategy::AreaRough)
        && strategy != Strategy::Facing
        && (!strategy.is_curve() || strategy == Strategy::Slot)
    {
        if let Ok(Some(level)) = crate::faces::level(p) {
            if level < -0.002 {
                op.settings.start_depth = Some(-level);
                op.depth = (-level + 3.).min(p.stock.thickness);
            }
        }
    }
    op
}

#[derive(serde::Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum GeometryQuery {
    Faces,
    PocketFaceDraft {
        origin: [f64; 3],
        direction: [f64; 3],
    },
    OutsideFaceDraft {
        origin: [f64; 3],
        direction: [f64; 3],
    },
    ChamferFaceDraft {
        origin: [f64; 3],
        direction: [f64; 3],
    },
    OutsideBoundaryDraft {
        origin: [f64; 3],
        direction: [f64; 3],
    },
    ChainDraft {
        origin: [f64; 3],
        direction: [f64; 3],
        strategy: crate::model::Strategy,
        #[serde(default)]
        single_edge: bool,
        #[serde(default)]
        existing_path: Vec<[f64; 3]>,
        #[serde(default)]
        edge_tolerance: Option<f64>,
    },
    SmoothFaceDraft {
        #[serde(default)]
        roughing: bool,
        origin: [f64; 3],
        direction: [f64; 3],
    },
    Survey,
    Selection {
        triangles: Vec<usize>,
    },
    PickFeature {
        origin: [f64; 3],
        direction: [f64; 3],
    },
    FeatureGeometry {
        feature: crate::features::Feature,
        strategy: crate::model::Strategy,
    },
    Face {
        triangle: usize,
    },
    Pick {
        origin: [f64; 3],
        direction: [f64; 3],
    },
    FeatureDraft {
        index: usize,
        strategy: crate::model::Strategy,
    },
    FacingDraft {
        triangle: usize,
    },
    ExteriorDraft {
        strategy: crate::model::Strategy,
    },
}

fn planar_face_operation(
    project: &Project,
    part: &crate::import::Part,
    face: &crate::faces::Face,
    strategy: crate::model::Strategy,
    underside: bool,
) -> Result<crate::model::Operation, String> {
    use crate::model::Strategy;
    if !face.horizontal && !underside {
        return Err("Select an upward horizontal planar target face".into());
    }
    let mut loops = crate::faces::boundary_loops(face)?;
    let area = |ring: &Vec<[f64; 3]>| {
        (0..ring.len())
            .map(|i| {
                let a = ring[i];
                let b = ring[(i + 1) % ring.len()];
                a[0] * b[1] - b[0] * a[1]
            })
            .sum::<f64>()
            .abs()
    };
    loops.sort_by(|a, b| area(b).total_cmp(&area(a)));
    if loops.is_empty() {
        return Err("The selected face has no boundary".into());
    }
    let mut op = operation_template(project, strategy);
    op.settings.path = loops.remove(0);
    if strategy == Strategy::SurfaceSmooth {
        op.settings.islands = loops;
    }
    if strategy == Strategy::StockRough {
        let z = op.settings.path[0][2];
        if op.settings.path.iter().any(|p| (p[2] - z).abs() > 1e-6) {
            return Err("Select an upward horizontal planar target face".into());
        }
        op.depth = -z;
        op.settings.outside_floor = !underside;
        op.settings.outside = underside;
    }
    op.settings.closed = true;
    op.settings.height_offset = Some(0.);
    crate::machining::link(&mut op, part);
    Ok(op)
}

fn outside_boundary_operation(
    project: &Project,
    part: &crate::import::Part,
    face: &crate::faces::Face,
) -> Result<crate::model::Operation, String> {
    use crate::{faces, model::Strategy};
    if face.normal[2] < -1. + 1e-8 {
        return planar_face_operation(project, part, face, Strategy::StockRough, true);
    }
    if face.horizontal {
        return Err("Select an exterior wall or the horizontal underside of the part".into());
    }
    let &[a, b] = face
        .segments
        .as_chunks::<2>()
        .0
        .iter()
        .filter(|[a, b]| (a[2] - b[2]).abs() <= 1e-6)
        .min_by(|[a, _], [b, _]| a[2].total_cmp(&b[2]))
        .ok_or(
            "This wall has no horizontal boundary. Pick the underside or a closed boundary chain",
        )?;
    let origin = std::array::from_fn(|i| (a[i] + b[i]) / 2. + face.normal[i] * 0.00005);
    let direction = face.normal.map(|n| -n);
    let (path, closed) = faces::machining_edges(part, origin, direction, false, Some(0.0001))?;
    if !closed || !faces::waste_side(part, origin, direction, &path, true)? {
        return Err("Select a wall whose lower edge forms a closed exterior boundary".into());
    }
    let mut op = operation_template(project, Strategy::StockRough);
    op.depth = -path[0][2];
    op.settings.path = path;
    op.settings.closed = true;
    op.settings.outside = true;
    op.settings.height_offset = Some(0.);
    crate::machining::link(&mut op, part);
    Ok(op)
}

pub fn geometry_query(project: &Project, query: GeometryQuery) -> Result<Value, String> {
    let part = project
        .part
        .as_ref()
        .ok_or("Import a model to select machining geometry")?;
    match query {
        GeometryQuery::ChamferFaceDraft { origin, direction } => {
            match crate::features::pick_chamfer(project, origin, direction) {
                Ok((draft, ids)) => {
                    let mesh = &part.geometry.mesh;
                    let fill: Vec<_> = ids
                        .into_iter()
                        .map(|id| mesh.triangles[id].map(|i| part.point(mesh.vertices[i as usize])))
                        .collect();
                    Ok(json!({"draft": draft, "selection": {"fill": fill, "outline": []}}))
                }
                Err(error) => Ok(
                    json!({"selection": crate::faces::pick(part, origin, direction)?, "unavailable": error}),
                ),
            }
        }
        GeometryQuery::PickFeature { origin, direction } => Ok(json!(
            crate::features::pick_feature(project, origin, direction)?
        )),
        GeometryQuery::Survey => crate::features::survey(project),
        GeometryQuery::Selection { triangles } => {
            Ok(json!(crate::faces::selection(part, &triangles)?))
        }
        GeometryQuery::FeatureGeometry { feature, strategy } => {
            // Resolve client selection against recognition; never trust submitted dimensions.
            let report = crate::features::recognize_level_for_selection(part, feature.opening_z)?;
            let found = report
                .features
                .iter()
                .find(|f| {
                    f.kind == feature.kind
                        && (f.center[0] - feature.center[0]).hypot(f.center[1] - feature.center[1])
                            < 0.002
                        && (f.bottom_z - feature.bottom_z).abs() < 0.002
                })
                .ok_or("Selected feature changed; recognize the model again")?;
            Ok(json!(crate::features::draft(project, found, strategy)?))
        }
        GeometryQuery::ChainDraft {
            origin,
            direction,
            strategy,
            single_edge,
            existing_path,
            edge_tolerance,
        } => {
            if !matches!(
                strategy,
                crate::model::Strategy::Trace
                    | crate::model::Strategy::Engrave
                    | crate::model::Strategy::Chamfer
                    | crate::model::Strategy::InsideProfile
                    | crate::model::Strategy::OutsideProfile
                    | crate::model::Strategy::StockRough
            ) {
                return Err("This operation does not use an edge chain".into());
            }
            let (points, closed) = if strategy == crate::model::Strategy::Engrave
                || strategy == crate::model::Strategy::Trace
            {
                (
                    crate::faces::pick_edges(part, origin, direction, single_edge)?,
                    !single_edge,
                )
            } else {
                crate::faces::machining_edges(part, origin, direction, single_edge, edge_tolerance)?
            };
            let (points, closed) = if existing_path.is_empty() {
                (points, closed)
            } else {
                crate::faces::join_chain(existing_path, points)?
            };
            let mut op = operation_template(project, strategy);
            op.settings.path = points;
            op.settings.closed = closed;
            op.settings.start_depth = None;
            op.depth = 0.5;
            if matches!(
                strategy,
                crate::model::Strategy::InsideProfile | crate::model::Strategy::OutsideProfile
            ) {
                op.settings.height_offset = Some(0.);
            }
            if strategy == crate::model::Strategy::StockRough {
                if !closed {
                    return Err("Outside clearing requires a closed planar contour".into());
                }
                op.settings.height_offset = Some(0.);
            }
            op.settings.outside =
                crate::faces::waste_side(part, origin, direction, &op.settings.path, closed)?;
            if strategy == crate::model::Strategy::StockRough && !op.settings.outside {
                return Err("Select an exterior wall or island boundary; use pocket clearing for an internal pocket".into());
            }

            if matches!(
                strategy,
                crate::model::Strategy::InsideProfile | crate::model::Strategy::OutsideProfile
            ) {
                op.strategy = if op.settings.outside {
                    crate::model::Strategy::OutsideProfile
                } else {
                    crate::model::Strategy::InsideProfile
                };
                op.name = op.strategy.label().into();
            }
            if strategy == crate::model::Strategy::Trace {
                op.settings.trace_offset = true;
            }
            crate::machining::link(&mut op, part);
            Ok(json!(op))
        }
        GeometryQuery::PocketFaceDraft { origin, direction } => {
            let value = geometry_query(
                project,
                GeometryQuery::SmoothFaceDraft {
                    origin,
                    direction,
                    roughing: true,
                },
            )?;
            let mut op: crate::model::Operation =
                serde_json::from_value(value).map_err(|e| e.to_string())?;
            op.strategy = crate::model::Strategy::Pocket;
            op.name = op.strategy.label().into();
            op.settings.clearing_boundary = Some(crate::operation::ClearingBoundary::Selected);
            op.settings.pocket_pattern = crate::operation::PocketPattern::Offset;
            crate::machining::link(&mut op, part);
            Ok(json!(op))
        }
        request @ (GeometryQuery::OutsideFaceDraft { origin, direction }
        | GeometryQuery::OutsideBoundaryDraft { origin, direction }) => {
            let face = crate::faces::pick(part, origin, direction)?;
            let draft = if matches!(request, GeometryQuery::OutsideBoundaryDraft { .. }) {
                outside_boundary_operation(project, part, &face)
            } else {
                planar_face_operation(
                    project,
                    part,
                    &face,
                    crate::model::Strategy::StockRough,
                    false,
                )
            };
            Ok(match draft {
                Ok(op) => json!({"draft":op,"selection":face}),
                Err(error) => json!({"selection":face,"unavailable":error}),
            })
        }
        GeometryQuery::SmoothFaceDraft {
            origin,
            direction,
            roughing,
        } => {
            let face = crate::faces::pick(part, origin, direction)?;
            Ok(json!(planar_face_operation(
                project,
                part,
                &face,
                if roughing {
                    crate::model::Strategy::AreaRough
                } else {
                    crate::model::Strategy::SurfaceSmooth
                },
                false,
            )?))
        }
        GeometryQuery::Faces => Ok(json!(crate::faces::list(part)?)),
        GeometryQuery::Face { triangle } => Ok(json!(crate::faces::face(part, triangle)?)),
        GeometryQuery::Pick { origin, direction } => {
            let face = crate::faces::pick(part, origin, direction)?;
            let lengths: Vec<f64> = face
                .segments
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| {
                    (0..3)
                        .map(|i| (pair[1][i] - pair[0][i]).powi(2))
                        .sum::<f64>()
                        .sqrt()
                })
                .collect();
            let inclination = face.normal[2].abs().clamp(0., 1.).acos().to_degrees();
            let mut value = json!(face);
            value["edge_lengths"] = json!(lengths);
            value["inclination_degrees"] = json!(inclination);
            Ok(value)
        }
        GeometryQuery::FacingDraft { triangle } => {
            Ok(json!(crate::faces::facing(project, triangle)?))
        }
        GeometryQuery::FeatureDraft { index, strategy } => {
            let report = crate::features::recognize_project(project)?;
            let feature = report
                .features
                .get(index)
                .ok_or("Recognize and select an available feature")?;
            let mut op = crate::features::draft(project, feature, strategy)?;
            op.strategy = strategy;
            op.name = format!("{} · selected {}", strategy.label(), feature.kind.label());
            crate::machining::link(&mut op, part);
            Ok(json!(op))
        }
        GeometryQuery::ExteriorDraft { strategy } => {
            use crate::model::Strategy;
            if !matches!(strategy, Strategy::StockRough | Strategy::OutsideProfile) {
                return Err(
                    "Choose outside clearing or outside contour for the part exterior".into(),
                );
            }
            let (min, max, bottom) = if strategy == Strategy::StockRough {
                crate::features::validate_closed(part, &AtomicBool::new(false))?;
                let b = part.bounds();
                ([b.min[0], b.min[1]], [b.max[0], b.max[1]], b.min[2])
            } else {
                let e = crate::features::recognize_project(project)?
                    .exterior
                    .ok_or("The selected setup does not have a supported rectangular exterior")?;
                (e.min, e.max, e.bottom_z)
            };
            let mut op = operation_template(project, strategy);
            op.x = min[0];
            op.y = min[1];
            op.width = max[0] - min[0];
            op.height = max[1] - min[1];
            op.depth = -bottom;
            op.settings.machining_face = project.setup_face;
            crate::machining::link(&mut op, part);
            Ok(json!(op))
        }
    }
}
pub fn simulate_project(
    project: &Project,
    progress: f64,
    resolution: usize,
) -> Result<Value, String> {
    simulate_project_budget(project, progress, resolution, 50_000_000)
}
pub fn simulate_project_budget(
    project: &Project,
    progress: f64,
    resolution: usize,
    limit: u64,
) -> Result<Value, String> {
    simulate_project_mode(project, progress, resolution, limit, false)
}
pub fn simulate_project_mode(
    project: &Project,
    progress: f64,
    resolution: usize,
    limit: u64,
    conservative: bool,
) -> Result<Value, String> {
    let path = post::playback_path(project, post::checked_geometry_path(project)?)?;
    simulate_review_path(project, &path, progress, resolution, limit, conservative)
}

pub(crate) fn simulate_review_path(
    project: &Project,
    path: &cam::Toolpath,
    progress: f64,
    resolution: usize,
    limit: u64,
    conservative: bool,
) -> Result<Value, String> {
    let sim = stock::simulate_mode(
        project,
        path,
        progress,
        resolution,
        &AtomicBool::new(false),
        limit,
        conservative,
    )?;
    Ok(
        json!({"summary":sim.summary,"heights":sim.heights,"mesh":sim.geometry.mesh,"surface_roles":sim.surface_roles}),
    )
}

pub fn stock_obj(project: &Project, progress: f64, resolution: usize) -> Result<String, String> {
    stock_obj_budget(project, progress, resolution, 50_000_000)
}
pub fn stock_obj_budget(
    project: &Project,
    progress: f64,
    resolution: usize,
    limit: u64,
) -> Result<String, String> {
    stock_obj_mode(project, progress, resolution, limit, false)
}
pub fn stock_obj_mode(
    project: &Project,
    progress: f64,
    resolution: usize,
    limit: u64,
    conservative: bool,
) -> Result<String, String> {
    let path = post::playback_path(project, post::checked_geometry_path(project)?)?;
    let simulation = stock::simulate_mode(
        project,
        &path,
        progress,
        resolution,
        &AtomicBool::new(false),
        limit,
        conservative,
    )?;
    stock::obj_data(&simulation)
}

/// The desktop and browser planners accept the same explicit blank allowances.
pub fn plan_project(
    project: &Project,
    command: Command,
    options: &crate::machining::PlanOptions,
) -> Result<crate::machining::Plan, String> {
    // Explicit replacement discards old operations before validating the planning
    // input. Stale geometry links or old overrides must not prevent rebuilding;
    // the newly planned paths still pass the full shared validation.
    let replacement = options.replace_operations.then(|| {
        let mut p = project.clone();
        p.operations.clear();
        p
    });
    let project = replacement.as_ref().unwrap_or(project);
    cam::validate_setup(project)?;
    match command {
        Command::PlanSurface => {
            crate::surface::from_stock(project, options, &AtomicBool::new(false))
        }
        Command::PlanStock => {
            crate::machining::from_stock(project, options, &AtomicBool::new(false))
        }
        _ => Err("Choose a stock or surface planner".into()),
    }
}
/// Reference values for unset editor fields; this query never edits the draft.
pub fn operation_defaults(
    project: &Project,
    op: &crate::model::Operation,
) -> Result<Value, String> {
    let mut base = op.clone();
    base.model_link = None;
    base.settings = Default::default();
    let record = project.library_tool(Some(op))?;
    let tool = project.operation_tool(&base).or_else(|_| {
        record.map_or_else(
            || Ok(project.tool.clone()),
            |t| t.cutting_tool(op.preset_id),
        )
    })?;
    let mut current = op.clone();
    current.model_link = None;
    current.settings.feed = None;
    let inherited_feed = project
        .operation_tool(&current)
        .map_or(tool.feed, |t| t.feed);
    current.settings.feed = op.settings.feed;
    current.settings.plunge = None;
    let inherited_plunge = project
        .operation_tool(&current)
        .map_or(tool.plunge, |t| t.plunge);
    let clearance = op.settings.clearance.unwrap_or(project.clearance);
    // A saved operation without the new mode keeps its original travel order.
    let spin = record.is_none_or(|t| t.clockwise);
    let milling_mode = op
        .settings
        .milling_mode
        .unwrap_or_else(|| crate::operation::inferred_milling_mode(op, spin));

    Ok(
        json!({"milling_mode":milling_mode,"chamfer_tip_depth":crate::operation::chamfer_tip_depth(project,op).ok(),"feed":inherited_feed,"plunge":inherited_plunge,"spindle_rpm":tool.spindle_rpm,"step_down":tool.step_down,"step_over_percent":tool.step_over*100.,"finish_feed":op.settings.feed.unwrap_or(inherited_feed),"clearance":project.clearance,"retract":clearance,"start_depth":0.,"surface_step":if op.strategy == crate::model::Strategy::WaterlineFinish {0.2} else {0.5},"surface_angle":0.,"path_tolerance":0.01,"peck_clearance":0.254,"pitch":record.filter(|r|r.kind==crate::tool_library::ToolKind::ThreadMill).map(|r|r.dimension("thread_pitch")),"thread_depth":0.3,"chamfer_width":0.3,"taper_angle":0.,"v_width":record.filter(|r|r.kind==crate::tool_library::ToolKind::ChamferMill).map(|r|r.dimension("tip_diameter")+2.*(op.depth-op.settings.axial_allowance)*(r.dimension("included_angle").to_radians()/2.).tan()),"tool_name":tool.name,"preset_name":record.and_then(|r|r.preset(op.preset_id).ok()).map(|p|p.name.clone())}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> String {
        serde_json::to_string(&Project::default()).unwrap()
    }
    #[test]
    fn inherited_drilling_references_follow_overrides_without_editing_the_project() {
        use crate::tool_library::{FeedMode, LibraryTool, ToolKind};
        let mut p = Project::default();
        p.ensure_tool_library();
        let mut drill = LibraryTool::new(1, 1, ToolKind::Drill);
        drill.presets[0].feed_mode = FeedMode::PerRevolution;
        drill.presets[0]
            .values
            .insert("feed_per_revolution".into(), 0.03);
        p.tool_library.tools = vec![drill];
        let op = &mut p.operations[0];
        op.strategy = crate::model::Strategy::DrillOnce;
        op.settings.spindle_rpm = Some(2000);
        op.settings.clearance = Some(8.);
        let before = serde_json::to_string(&p).unwrap();
        let refs = operation_defaults(&p, &p.operations[0]).unwrap();
        assert_eq!(refs["feed"], 60.);
        assert_eq!(refs["plunge"], 60.);
        assert_eq!(refs["retract"], 8.);
        assert_eq!(serde_json::to_string(&p).unwrap(), before);
        let mut op = p.operations[0].clone();
        op.settings.feed = Some(70.);
        op.settings.plunge = Some(30.);
        let refs = operation_defaults(&p, &op).unwrap();
        assert_eq!(refs["feed"], 60.);
        assert_eq!(refs["plunge"], 70.);
        assert_eq!(refs["finish_feed"], 70.);
    }
    #[test]
    fn malformed_commands_and_projects_are_errors() {
        assert!("not-a-command".parse::<Command>().is_err());
        assert!(execute("not-json", Command::Generate).is_err());
        let data = sample();
        let before = data.clone();
        assert!(execute(&data, Command::Simulate).is_ok());
        assert_eq!(data, before);
    }
    #[test]
    fn enabled_pocket_above_the_faced_surface_is_reported_as_no_cut() {
        use crate::model::Strategy;
        let mut p = Project {
            part: None,
            ..Project::default()
        };
        let mut pocket = p.operations[0].clone();
        pocket.depth = 1.;
        let mut face = pocket.clone();
        face.strategy = Strategy::Facing;
        face.name = "Face 2 mm".into();
        face.x = 0.;
        face.y = 0.;
        face.width = p.stock.width;
        face.height = p.stock.height;
        face.depth = 2.;
        let mut disabled = pocket.clone();
        disabled.enabled = false;
        p.operations = vec![face, pocket, disabled];

        let review = execute_project(&p, Command::Review).unwrap();
        let moves = review["moves"].as_array().unwrap();
        assert!(!moves.is_empty());
        assert!(moves.iter().all(|m| m["operation"] == 0));
        let issues = review["issues"].as_array().unwrap();
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0]["id"], "no_cutting_moves:1");
        assert_eq!(issues[0]["severity"], "warning");
        assert_eq!(issues[0]["target"]["index"], 1);
    }

    #[test]
    fn browser_export_matches_native_and_rejects_invalid_paths() {
        let p = Project::default();
        assert_eq!(
            execute(&sample(), Command::Export).unwrap(),
            json!(post::gcode(&p).unwrap())
        );
        assert!(!execute(&sample(), Command::Generate).unwrap()["moves"]
            .as_array()
            .unwrap()
            .is_empty());
        let mut bad = p;
        bad.operations[0].depth = -1.0;
        assert!(execute(&serde_json::to_string(&bad).unwrap(), Command::Export).is_err());
    }
}
