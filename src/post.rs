use crate::process::Process;
use crate::{
    cam::{generate, Motion, Move, Point3},
    model::Project,
};
use serde::{Deserialize, Serialize};
use std::fmt::Write;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PostProcessor {
    #[default]
    Generic,
    Mach3,
    Grbl,
    LinuxCnc,
    Klipper,
}

impl PostProcessor {
    pub const ALL: [Self; 5] = [
        Self::Generic,
        Self::Mach3,
        Self::Grbl,
        Self::LinuxCnc,
        Self::Klipper,
    ];
    pub fn id(self) -> &'static str {
        match self {
            Self::Generic => "generic",
            Self::Mach3 => "mach3",
            Self::Grbl => "grbl",
            Self::LinuxCnc => "linuxcnc",
            Self::Klipper => "klipper",
        }
    }
    pub fn parse(id: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|p| p.id() == id)
            .ok_or_else(|| format!("Unknown postprocessor '{id}'; use --posts"))
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Generic => "Generic metric",
            Self::Mach3 => "Mach3 Mill",
            Self::Grbl => "GRBL 1.1",
            Self::LinuxCnc => "LinuxCNC",
            Self::Klipper => "Klipper (planned)",
        }
    }
    pub fn compatible(self, process: Process) -> bool {
        match self {
            Self::Generic => true,
            Self::Klipper => process == Process::Printing3d,
            _ => process == Process::Milling,
        }
    }
    pub fn ready(self, process: Process) -> bool {
        process == Process::Milling && self != Self::Klipper
    }
    pub fn supports_splines(self) -> bool {
        self == Self::LinuxCnc
    }
    pub fn extension(self) -> &'static str {
        if self == Self::Klipper {
            "gcode"
        } else {
            "nc"
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkOffset {
    #[default]
    G54,
    G55,
    G56,
    G57,
    G58,
    G59,
}
impl WorkOffset {
    pub const ALL: [Self; 6] = [
        Self::G54,
        Self::G55,
        Self::G56,
        Self::G57,
        Self::G58,
        Self::G59,
    ];
    pub fn code(self) -> &'static str {
        match self {
            Self::G54 => "G54",
            Self::G55 => "G55",
            Self::G56 => "G56",
            Self::G57 => "G57",
            Self::G58 => "G58",
            Self::G59 => "G59",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Coolant {
    #[default]
    Off,
    Flood,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MotionOutput {
    Linear,
    Circular,
    Spline,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PostSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion_output: Option<MotionOutput>,
    #[serde(default)]
    pub linearize_arcs: bool,
    #[serde(default)]
    pub use_tool_coolant: bool,
    pub processor: PostProcessor,
    pub work_offset: WorkOffset,
    pub coolant: Coolant,
}
impl PostSettings {
    pub fn motion_output(&self) -> MotionOutput {
        self.motion_output.unwrap_or(if self.linearize_arcs {
            MotionOutput::Linear
        } else {
            MotionOutput::Circular
        })
    }

    fn arc_center_mode(&self) -> &'static str {
        match self.motion_output() {
            MotionOutput::Linear => "",
            MotionOutput::Circular | MotionOutput::Spline => "G91.1\n",
        }
    }
    pub fn for_process(process: Process) -> Self {
        Self {
            processor: if process == Process::Printing3d {
                PostProcessor::Klipper
            } else {
                PostProcessor::Generic
            },
            ..Self::default()
        }
    }
    pub fn validate(&self, process: Process) -> Result<(), String> {
        if !self.processor.compatible(process) {
            return Err(format!(
                "{} is not compatible with {}",
                self.processor.label(),
                process.label()
            ));
        }
        if self.motion_output() == MotionOutput::Spline && !self.processor.supports_splines() {
            return Err("G5 cubic spline output requires the LinuxCNC postprocessor".into());
        }
        Ok(())
    }
}

/// Complete NC preflight shared by validation and export.
pub fn checked_path(project: &Project) -> Result<crate::cam::Toolpath, String> {
    project.post.validate(project.process)?;
    if !project.post.processor.ready(project.process) {
        return Err(format!(
            "{} export for {} is not implemented yet",
            project.post.processor.label(),
            project.process.label()
        ));
    }
    let path = checked_geometry_path(project)?;
    validate_tool_changes(project)?;
    validate_manual_routes(project, &path)?;
    Ok(path)
}

/// Path planning/simulation does not require an export tool-change configuration.
/// Geometry, setup, tool capability and fixture preflight remain mandatory.
pub fn checked_geometry_path(project: &Project) -> Result<crate::cam::Toolpath, String> {
    let path = generate(project)?;
    crate::collision::check(project, &path)?;
    Ok(path)
}
fn manual(project: &Project) -> bool {
    let mut tools = std::collections::BTreeSet::new();
    for op in project.operations.iter().filter(|o| o.enabled) {
        tools.insert(op.tool_id.or(project.active_tool));
    }
    let mode = project
        .machine
        .as_ref()
        .map_or(crate::machine::ChangeMode::MountedTool, |m| {
            m.tool_changer.mode
        });
    mode == crate::machine::ChangeMode::Manual
        || (mode == crate::machine::ChangeMode::MountedTool && tools.len() > 1)
}
fn manual_change(
    output: &mut String,
    project: &Project,
    op: &crate::model::Operation,
) -> Result<(), String> {
    let record = project
        .library_tool(Some(op))?
        .ok_or("Manual tool changes require library tools")?;
    let p = project
        .machine
        .as_ref()
        .and_then(|m| m.tool_changer.manual_position)
        .ok_or("Configure a manual tool-change position in Setup / Machine")?;
    writeln!(
        output,
        "G0 Z{:.4}\nM5\nM9\nG0 Z{:.4}\nG0 X{:.4} Y{:.4}",
        project.travel_clearance(),
        p[2],
        p[0],
        p[1]
    )
    .unwrap();
    writeln!(
        output,
        "(MANUAL CHANGE - T{} {} - calibrated H{})",
        record.post.number,
        comment(&record.name),
        record
            .post
            .length_offset
            .ok_or("Assign a calibrated H length-offset register to every manual-change tool")?
    )
    .unwrap();
    if project.post.processor == PostProcessor::LinuxCnc {
        // LinuxCNC's configured hal_manualtoolchange provides the operator handshake.
        writeln!(output, "T{} M6", record.post.number).unwrap();
    } else {
        // M0 is mandatory; M1 can be disabled by the controller's optional-stop switch.
        writeln!(output, "T{}\nM0", record.post.number).unwrap();
    }
    writeln!(
        output,
        "G21\nG90\nG17\n{}G94\nG40\nG80\n{}",
        project.post.arc_center_mode(),
        project.post.work_offset.code()
    )
    .unwrap();
    writeln!(
        output,
        "G43 H{}\nG0 Z{:.4}",
        record.post.length_offset.unwrap(),
        project.travel_clearance()
    )
    .unwrap();
    Ok(())
}

// The previous tool's XY is only the start of the next operation's positioning
// rapid. After a station change, rejoin at the far end of that rapid instead.
fn change_entry(moves: &[Move], index: usize, clearance: f64) -> (usize, Point3) {
    let first = &moves[index];
    for (i, movement) in moves.iter().enumerate().skip(index) {
        if movement.operation != first.operation || movement.motion != Motion::Rapid {
            break;
        }
        if movement.from.x == movement.to.x && movement.from.y == movement.to.y {
            continue;
        }
        if (movement.to.z - movement.from.z).abs() < 1e-9
            && movement.to.z <= clearance
            && moves
                .get(i + 1)
                .is_some_and(|next| next.operation == first.operation)
        {
            return (i + 1, movement.to);
        }
        break;
    }
    (index, first.from)
}

fn change_route(start: Point3, entry: Point3, station: Point3, z: f64) -> [Point3; 6] {
    [
        start,
        Point3 {
            z: station.z,
            ..start
        },
        station,
        Point3 { z, ..station },
        Point3 { z, ..entry },
        entry,
    ]
}

fn validate_manual_routes(project: &Project, path: &crate::cam::Toolpath) -> Result<(), String> {
    if !manual(project)
        && !project.machine.as_ref().is_some_and(|m| {
            m.tool_changer.mode == crate::machine::ChangeMode::MillingAtc
                && m.tool_changer.manual_position.is_some()
        })
    {
        return Ok(());
    }
    let machine = project
        .machine
        .as_ref()
        .ok_or("Manual changes need a machine setup")?;
    let p = machine
        .tool_changer
        .manual_position
        .ok_or("Configure a manual tool-change position in Setup / Machine")?;
    let position = Point3 {
        x: p[0],
        y: p[1],
        z: p[2],
    };
    if position.z < project.travel_clearance() {
        return Err("Manual tool-change Z must be at or above setup travel clearance".into());
    }
    let mut routes = crate::cam::Toolpath {
        arcs: Vec::new(),
        moves: Vec::new(),
        cut_length: 0.,
        rapid_length: 0.,
        estimated_seconds: 0.,
    };
    let mut last = None;
    let mut previous_index = None;
    for (index, movement) in path.moves.iter().enumerate() {
        let id = project
            .library_tool(Some(&project.operations[movement.operation]))?
            .map(|t| t.id);
        if id != last && previous_index.is_some() {
            let clearance = project.travel_clearance();
            let (_, entry) = change_entry(&path.moves, index, clearance);
            let route = change_route(movement.from, entry, position, clearance);
            let old = previous_index.unwrap_or(movement.operation);
            for (leg, pair) in route.windows(2).enumerate() {
                let (from, to) = (pair[0], pair[1]);
                let operation = if leg < 2 { old } else { movement.operation };
                if from.distance(to) <= 1e-9 {
                    continue;
                }
                let m = Move {
                    from,
                    to,
                    motion: Motion::Rapid,
                    feed: machine.rapid_feed,
                    operation,
                };
                machine.check_point(from)?;
                machine.check_point(to)?;
                machine.check_move(&m)?;
                routes.moves.push(m);
            }
        }
        last = id;
        previous_index = Some(movement.operation);
    }
    crate::collision::check(project, &routes)
}

/// Metric, absolute G-code. Regenerates and preflights current project data.
pub fn gcode(project: &Project) -> Result<String, String> {
    let path = checked_path(project)?;
    let processor = project.post.processor;
    let motion_output = project.post.motion_output();
    let native_arcs =
        motion_output != MotionOutput::Linear && crate::arcs::preflight(project, &path)?;
    let percent = matches!(processor, PostProcessor::Mach3 | PostProcessor::LinuxCnc);
    let mut output = String::new();
    if percent {
        output.push_str("%\n");
    }
    writeln!(
        output,
        "(OpenSourceCAM {} - {})",
        env!("CARGO_PKG_VERSION"),
        processor.label()
    )
    .unwrap();
    let automatic = project
        .machine
        .as_ref()
        .is_some_and(|m| m.tool_changer.mode == crate::machine::ChangeMode::MillingAtc);
    let manual = manual(project);
    output.push_str(if automatic {
        "(Metric - stock top Z0 - controller-managed ATC)\n"
    } else if manual {
        "(Metric - stock top Z0 - manual changes with calibrated tool lengths)\n"
    } else {
        "(Metric - stock top Z0 - mounted single tool)\n"
    });
    if project.part.is_some() {
        output.push_str(
            if project
                .operations
                .iter()
                .any(|op| op.enabled && op.model_link.is_some())
            {
                "(Imported target - linked machining operations)\n"
            } else {
                "(Manual operations - imported model is a reference)\n"
            },
        );
    }
    writeln!(output, "(Project: {})", comment(&project.name)).unwrap();
    output.push_str("G21\nG90\nG17\n");
    output.push_str(project.post.arc_center_mode());
    output.push_str("G94\nG40\nG49\nG80\n");
    writeln!(output, "{}", project.post.work_offset.code()).unwrap();
    if matches!(processor, PostProcessor::Mach3 | PostProcessor::LinuxCnc) {
        output.push_str("G61\n");
    }
    output.push_str("M9\n");
    let first = &project.operations[path.moves.first().ok_or("No generated moves")?.operation];
    let first_tool = project.operation_tool(first)?;
    let first_record = project.library_tool(Some(first))?;
    let initial_coolant = tool_coolant(project, first)?;
    writeln!(
        output,
        "(Tool: {} / diameter {:.4} mm)",
        comment(&first_tool.name),
        first_tool.diameter
    )
    .unwrap();
    if manual {
        let record = first_record.ok_or("Manual changes require library tools")?;
        writeln!(
            output,
            "(START WITH T{} ALREADY MOUNTED AND CALIBRATED)\nM5\nT{}\nG43 H{}",
            record.post.number,
            record.post.number,
            record.post.length_offset.unwrap()
        )
        .unwrap();
    }
    if automatic {
        output.push_str("M5\n");
        let record = first_record.ok_or("ATC requires a library tool")?;
        writeln!(
            output,
            "T{} M6\nG21\nG90\nG17\n{}G94\nG40\nG80\n{}\nG43 H{}",
            record.post.number,
            project.post.arc_center_mode(),
            project.post.work_offset.code(),
            record
                .post
                .length_offset
                .ok_or("ATC requires a length offset")?
        )
        .unwrap();
    }
    // With ATC, the configured M6 routine establishes safe changer positioning
    // before compensation is enabled. The CAM program does not guess its path.
    writeln!(output, "G0 Z{:.4}", project.travel_clearance()).unwrap();
    {
        // Establish the validated start for every mounting mode, including an
        // omitted zero-distance planner move or a previous controller position.
        let start = path.moves.first().ok_or("No generated moves")?.from;
        writeln!(output, "G0 X{:.4} Y{:.4}", start.x, start.y).unwrap();
    }
    writeln!(
        output,
        "{} S{}",
        if first_record.is_none_or(|t| t.clockwise) {
            "M3"
        } else {
            "M4"
        },
        first_tool.spindle_rpm
    )
    .unwrap();
    if initial_coolant == Coolant::Flood {
        output.push_str("M8\n");
    }
    if !native_arcs && !path.arcs.is_empty() {
        output.push_str("(Analytical arcs linearized by setting or conservative arc preflight)\n");
    }
    let mut posted = path
        .moves
        .first()
        .map_or(crate::cam::Point3::default(), |m| crate::cam::Point3 {
            x: round(m.from.x, 4),
            y: round(m.from.y, 4),
            z: round(m.from.z, 4),
        });
    let mut skip_until = 0;
    let arcs: std::collections::BTreeMap<_, _> = path.arcs.iter().map(|a| (a.start, a)).collect();
    let mut current_op = None;
    let mut current_tool = first_record.map(|t| t.id);
    let mut current_rpm = first_tool.spindle_rpm;
    let mut current_coolant = initial_coolant;
    for (mut movement_index, mut movement) in path.moves.iter().enumerate() {
        if movement_index < skip_until {
            continue;
        }
        if current_op != Some(movement.operation) {
            current_op = Some(movement.operation);
            let op = &project.operations[movement.operation];
            let tool = project.operation_tool(op)?;
            let record = project.library_tool(Some(op))?;
            let coolant = tool_coolant(project, op)?;
            let id = record.map(|t| t.id);
            if current_tool != id {
                let clearance = project.travel_clearance();
                let entry = if project
                    .machine
                    .as_ref()
                    .is_some_and(|m| m.tool_changer.manual_position.is_some())
                {
                    let (resume, entry) = change_entry(&path.moves, movement_index, clearance);
                    if resume > movement_index {
                        movement_index = resume;
                        movement = &path.moves[resume];
                        skip_until = resume + 1;
                    }
                    entry
                } else {
                    movement.from
                };
                let record = record.ok_or("Missing operation tool")?;
                if manual {
                    manual_change(&mut output, project, op)?;
                } else {
                    if let Some(p) = project
                        .machine
                        .as_ref()
                        .and_then(|m| m.tool_changer.manual_position)
                    {
                        writeln!(
                            output,
                            "G0 Z{:.4}\nM5\nM9\nG0 Z{:.4}\nG0 X{:.4} Y{:.4}",
                            project.travel_clearance(),
                            p[2],
                            p[0],
                            p[1]
                        )
                        .unwrap();
                    } else {
                        writeln!(output, "G0 Z{:.4}", project.travel_clearance()).unwrap();
                    }
                    writeln!(
                        output,
                        "M5\nM9\nT{} M6\nG21\nG90\nG17\n{}G94\nG40\nG80\n{}\nG43 H{}\nG0 Z{:.4}",
                        record.post.number,
                        project.post.arc_center_mode(),
                        project.post.work_offset.code(),
                        record
                            .post
                            .length_offset
                            .ok_or("ATC requires a length offset")?,
                        project.travel_clearance()
                    )
                    .unwrap();
                }
                writeln!(output, "G0 X{:.4} Y{:.4}", entry.x, entry.y).unwrap();
                if (entry.z - clearance).abs() > 1e-9 {
                    writeln!(output, "G0 Z{:.4}", entry.z).unwrap();
                }
                posted = Point3 {
                    x: round(entry.x, 4),
                    y: round(entry.y, 4),
                    z: round(entry.z, 4),
                };
                writeln!(
                    output,
                    "{} S{}",
                    if record.clockwise { "M3" } else { "M4" },
                    tool.spindle_rpm
                )
                .unwrap();
                if coolant == Coolant::Flood {
                    output.push_str("M8\n");
                }
            } else {
                if tool.spindle_rpm != current_rpm {
                    writeln!(
                        output,
                        "{} S{}",
                        if record.is_none_or(|t| t.clockwise) {
                            "M3"
                        } else {
                            "M4"
                        },
                        tool.spindle_rpm
                    )
                    .unwrap();
                }
                if coolant != current_coolant {
                    output.push_str(if coolant == Coolant::Flood {
                        "M8\n"
                    } else {
                        "M9\n"
                    });
                }
            }
            current_tool = id;
            current_rpm = tool.spindle_rpm;
            current_coolant = coolant;
            writeln!(
                output,
                "(Operation {}: {})",
                movement.operation + 1,
                comment(&op.name)
            )
            .unwrap();
        }
        if native_arcs {
            if let Some(arc) = arcs.get(&movement_index) {
                let end = crate::arcs::endpoint(&path, arc);
                if motion_output == MotionOutput::Spline {
                    if let Some(splines) = crate::arcs::splines(project, &path, arc, posted) {
                        for spline in splines {
                            spline.write(&mut output, movement.feed);
                        }
                        posted.x = round(end.x, 6);
                        posted.y = round(end.y, 6);
                        skip_until = arc.end;
                        continue;
                    }
                }
                let line = format!(
                    "{} X{:.6} Y{:.6} Z{:.6} I{:.6} J{:.6} F{:.4}",
                    if arc.sweep < 0. { "G2" } else { "G3" },
                    end.x,
                    end.y,
                    end.z,
                    arc.center[0] - posted.x,
                    arc.center[1] - posted.y,
                    movement.feed
                );
                let start_radius = (posted.x - arc.center[0]).hypot(posted.y - arc.center[1]);
                let end_radius = (end.x - arc.center[0]).hypot(end.y - arc.center[1]);
                // Small circles whose rounded entry no longer fits the curve,
                // and lines too long for GRBL, retain validated G1 samples.
                if start_radius < 0.001
                    || (start_radius - end_radius).abs() > start_radius * 0.001
                    || (processor == PostProcessor::Grbl && line.len() >= 80)
                {
                    // Fall through to the ordinary first linear sample below.
                } else {
                    output.push_str(&line);
                    output.push('\n');
                    posted = crate::cam::Point3 {
                        x: round(end.x, 6),
                        y: round(end.y, 6),
                        z: round(end.z, 6),
                    };
                    skip_until = arc.end;
                    continue;
                }
            }
        }
        // Match the native arc's XY precision on its entry block. Rounding a
        // short fillet's tangent point to four decimals can change its starting
        // radius enough to force a fallback to a series of straight cuts.
        let xy_places = if native_arcs && arcs.contains_key(&(movement_index + 1)) {
            6
        } else {
            4
        };
        match movement.motion {
            Motion::Rapid => {
                if (movement.from.z - movement.to.z).abs() > 1e-7 {
                    writeln!(output, "G0 Z{:.4}", movement.to.z).unwrap();
                } else {
                    writeln!(
                        output,
                        "G0 X{:.xy_places$} Y{:.xy_places$}",
                        movement.to.x, movement.to.y
                    )
                    .unwrap();
                }
            }
            motion => {
                let _ = motion;
                let feed = movement.feed;
                writeln!(
                    output,
                    "G1 X{:.xy_places$} Y{:.xy_places$} Z{:.4} F{:.4}",
                    movement.to.x, movement.to.y, movement.to.z, feed
                )
                .unwrap();
            }
        }
        if movement.motion == Motion::Rapid {
            if (movement.from.z - movement.to.z).abs() > 1e-7 {
                posted.z = round(movement.to.z, 4);
            } else {
                posted.x = round(movement.to.x, xy_places);
                posted.y = round(movement.to.y, xy_places);
            }
        } else {
            posted = crate::cam::Point3 {
                x: round(movement.to.x, xy_places),
                y: round(movement.to.y, xy_places),
                z: round(movement.to.z, 4),
            };
        }
    }
    writeln!(
        output,
        "G0 Z{:.4}\nM5\nM9\n{}",
        project.travel_clearance(),
        if processor == PostProcessor::Generic {
            "M2"
        } else {
            "M30"
        }
    )
    .unwrap();
    if percent {
        output.push_str("%\n");
    }
    Ok(output)
}

fn tool_coolant(project: &Project, op: &crate::model::Operation) -> Result<Coolant, String> {
    if !project.post.use_tool_coolant || project.tool_library.tools.is_empty() {
        return Ok(project.post.coolant);
    }
    Ok(match project.library_tool(Some(op))? {
        Some(t) => t.preset(op.preset_id)?.coolant,
        None => Coolant::Off,
    })
}

pub fn validate_tool_changes(project: &Project) -> Result<(), String> {
    use crate::machine::ChangeMode;
    let automatic = project
        .machine
        .as_ref()
        .is_some_and(|m| m.tool_changer.mode == ChangeMode::MillingAtc);
    let mut used = std::collections::BTreeSet::new();
    let mut pockets = std::collections::BTreeSet::new();
    let mut numbers = std::collections::BTreeSet::new();
    let mut offsets = std::collections::BTreeSet::new();
    for op in project.operations.iter().filter(|op| op.enabled) {
        if let Some(tool) = project.library_tool(Some(op))? {
            if tool.post.mount_offset.iter().any(|v| v.abs() > 1e-9) {
                return Err(
                    "Nonzero head mounting offsets require a supported kinematics configuration"
                        .into(),
                );
            }
            if tool.post.break_control {
                return Err("Tool break-control cycles are not implemented for this post".into());
            }
            if automatic && used.insert(tool.id) {
                let machine = project.machine.as_ref().ok_or("ATC requires a machine")?;
                if !matches!(
                    project.post.processor,
                    PostProcessor::Mach3 | PostProcessor::LinuxCnc
                ) {
                    return Err(
                        "This post does not support ATC; choose Mach3 Mill or LinuxCNC".into(),
                    );
                }
                if !machine.tool_changer.controller_managed {
                    return Err(
                        "Configure a controller-managed safe M6 routine before ATC export".into(),
                    );
                }
                let pocket = tool
                    .post
                    .pocket
                    .ok_or("Every ATC tool requires a pocket assignment")?;
                if pocket > machine.tool_changer.capacity
                    || !pockets.insert(pocket)
                    || !numbers.insert(tool.post.number)
                {
                    return Err(
                        "ATC pocket/tool assignments conflict or exceed machine capacity".into(),
                    );
                }
                let offset = tool
                    .post
                    .length_offset
                    .ok_or("Every ATC tool requires a calibrated length-offset register")?;
                if !offsets.insert(offset) {
                    return Err(
                        "Different ATC tools require separate calibrated length-offset registers"
                            .into(),
                    );
                }
                if tool.post.manual_change {
                    return Err(
                        "A manual-change tool cannot be used in automatic tool-change mode".into(),
                    );
                }
            } else {
                used.insert(tool.id);
            }
        } else if automatic {
            return Err("ATC requires library tool assignments".into());
        }
    }
    if manual(project) {
        if project.post.processor == PostProcessor::Grbl {
            return Err("GRBL has no M6 or calibrated H registers. Plan/simulate multiple tools here; export one tool per file for a manual change and re-zero between programs".into());
        }
        let machine = project
            .machine
            .as_ref()
            .ok_or("Manual changes require machine setup")?;
        if project.post.processor == PostProcessor::LinuxCnc
            && !machine.tool_changer.controller_managed
        {
            return Err("Enable the configured LinuxCNC manual M6 / hal_manualtoolchange handshake in Setup / Machine; no ATC is required".into());
        }
        if machine.tool_changer.manual_position.is_none() {
            return Err("Configure a manual tool-change position in Setup / Machine".into());
        }
        let mut ids = std::collections::BTreeSet::new();
        let mut numbers = std::collections::BTreeSet::new();
        let mut registers = std::collections::BTreeSet::new();
        for op in project.operations.iter().filter(|o| o.enabled) {
            let tool = project
                .library_tool(Some(op))?
                .ok_or("Manual changes require library tool assignments")?;
            if ids.insert(tool.id) {
                if !numbers.insert(tool.post.number) {
                    return Err("Different manual-change tools need unique tool numbers".into());
                }
                let h=tool.post.length_offset.ok_or("Assign a calibrated H length-offset register to each manual-change tool in the tool library")?;
                if !registers.insert(h) {
                    return Err(
                        "Different manual-change tools require separate calibrated H registers"
                            .into(),
                    );
                }
            }
        }
    }
    Ok(())
}

fn comment(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_ascii_alphanumeric() || " ._- /".contains(*c))
        .take(32)
        .collect()
}

fn round(value: f64, places: usize) -> f64 {
    // Use the exact same tie handling as the NC formatter, including values
    // such as 0.03125. Multiplication followed by round() is not equivalent.
    format!("{value:.places$}")
        .parse()
        .expect("Formatted coordinate")
}

/// Playback includes the configured approach, exchange estimate and return.
/// Controller-managed M6 internals are not invented when no position is supplied.
pub fn playback_path(
    project: &Project,
    path: crate::cam::Toolpath,
) -> Result<crate::cam::Toolpath, String> {
    decorate_playback(project, path, true)
}

pub(crate) fn inspection_playback(
    project: &Project,
    path: crate::cam::Toolpath,
) -> Result<crate::cam::Toolpath, String> {
    decorate_playback(project, path, false)
}

fn decorate_playback(
    project: &Project,
    mut path: crate::cam::Toolpath,
    checked: bool,
) -> Result<crate::cam::Toolpath, String> {
    let Some(machine) = project.machine.as_ref() else {
        return Ok(path);
    };
    let original = std::mem::take(&mut path.moves);
    let mut mapping = Vec::with_capacity(original.len() + 1);
    let mut routes = crate::cam::Toolpath {
        arcs: vec![],
        moves: vec![],
        cut_length: 0.,
        rapid_length: 0.,
        estimated_seconds: 0.,
    };
    let mut previous: Option<usize> = None;
    let mut resume = 0;
    for (index, m) in original.iter().enumerate() {
        if index < resume {
            mapping.push(path.moves.len());
            continue;
        }
        if let Some(old) = previous {
            if project.operations[old].tool_id.or(project.active_tool)
                != project.operations[m.operation]
                    .tool_id
                    .or(project.active_tool)
            {
                let start = m.from;
                let clearance = project.travel_clearance();
                let configured = machine.tool_changer.manual_position;
                let p = configured.unwrap_or([start.x, start.y, clearance]);
                if p.iter().any(|v| !v.is_finite()) || p[2] < clearance {
                    return Err(
                        "Tool-change position must be finite and at or above travel clearance"
                            .into(),
                    );
                }
                let station = Point3 {
                    x: p[0],
                    y: p[1],
                    z: p[2],
                };
                let entry = if configured.is_some() {
                    let (next, entry) = change_entry(&original, index, clearance);
                    resume = next;
                    entry
                } else {
                    start
                };
                let route = change_route(start, entry, station, clearance);
                let mut push = |from: Point3,
                                to: Point3,
                                operation: usize,
                                motion: Motion|
                 -> Result<(), String> {
                    if from.distance(to) < 1e-9 && !matches!(motion, Motion::ToolChange { .. }) {
                        return Ok(());
                    }
                    let movement = Move {
                        from,
                        to,
                        operation,
                        motion,
                        feed: machine.rapid_feed,
                    };
                    if checked {
                        machine.check_point(from)?;
                        machine.check_point(to)?;
                        machine.check_move(&movement)?;
                    }
                    if movement.motion == Motion::Rapid {
                        routes.moves.push(movement.clone());
                    }
                    path.moves.push(movement);
                    Ok(())
                };
                push(route[0], route[1], old, Motion::Rapid)?;
                push(route[1], route[2], old, Motion::Rapid)?;
                push(
                    station,
                    station,
                    old,
                    Motion::ToolChange {
                        seconds: machine.tool_changer.change_seconds,
                        route_known: configured.is_some(),
                    },
                )?;
                for pair in route[2..].windows(2) {
                    push(pair[0], pair[1], m.operation, Motion::Rapid)?;
                }
            }
        }
        mapping.push(path.moves.len());
        previous = Some(m.operation);
        if index >= resume {
            path.moves.push(m.clone());
        }
        if path.moves.len() > 200_000 {
            return Err("Tool-change playback exceeds the path move limit".into());
        }
    }
    mapping.push(path.moves.len());
    for arc in &mut path.arcs {
        arc.start = mapping[arc.start];
        arc.end = mapping[arc.end - 1] + 1;
    }
    path.estimated_seconds = path.moves.iter().map(Move::seconds).sum();
    path.rapid_length = path
        .moves
        .iter()
        .filter(|m| m.motion == Motion::Rapid)
        .map(|m| m.from.distance(m.to))
        .sum();
    if checked {
        crate::collision::check(project, &routes)?;
    }
    Ok(path)
}
