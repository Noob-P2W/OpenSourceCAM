//! Illustrative tool/holder surfaces shared by both UIs, never collision geometry.
use crate::tool_library::{LibraryTool, ToolKind, ToolLibrary};

/// The same tip-at-zero assembly is used by the library and moving-tool display.
pub fn meshes(tool: &LibraryTool, library: &ToolLibrary) -> [crate::import::Mesh; 2] {
    let mut meshes = std::array::from_fn(|_| crate::import::Mesh {
        vertices: Vec::new(),
        triangles: Vec::new(),
    });
    for (vertices, cutting) in assembly(tool, library) {
        let mesh = &mut meshes[usize::from(cutting)];
        let base = mesh.vertices.len() as u32;
        mesh.vertices.extend(vertices);
        mesh.triangles.push([base, base + 1, base + 2]);
    }
    meshes
}

#[derive(serde::Serialize)]
pub struct PlaybackTool {
    pub library_id: Option<u64>,
    pub number: Option<u32>,
    pub name: String,
    pub cutting_diameter: f64,
    pub shaft_diameter: f64,
    pub holder_start: Option<f64>,
    pub meshes: [crate::import::Mesh; 2],
    pub min: [f64; 3],
    pub max: [f64; 3],
}

/// Resolve the effective operation binding without changing the project. Older
/// single-tool jobs use their setup dimensions, with library defaults for absent
/// assembly data. This surface is illustrative, never collision/cutting geometry.
pub fn playback(project: &crate::model::Project, index: usize) -> Result<PlaybackTool, String> {
    let op = project.operations.get(index).ok_or("Operation not found")?;
    let legacy;
    let selected = project.library_tool(Some(op))?;
    let tool = if let Some(tool) = selected {
        tool
    } else {
        use crate::machine::{CutterKind, Tooling};
        let mut record = LibraryTool::new(0, 1, ToolKind::FlatEndMill);
        record.name = project.tool.name.clone();
        record
            .geometry
            .insert("diameter".into(), project.tool.diameter);
        record
            .geometry
            .insert("shaft_diameter".into(), project.tool.diameter);
        if let Some(Tooling::Milling {
            kind,
            flute_length,
            overall_length,
            stickout,
            shank_diameter,
            ..
        }) = project.machine.as_ref().map(|m| &m.tooling)
        {
            if *kind == CutterKind::Drill {
                record.kind = ToolKind::Drill;
            }
            for (key, value) in [
                ("flute_length", *flute_length),
                ("overall_length", *overall_length),
                ("stickout", *stickout),
                ("shaft_diameter", *shank_diameter),
            ] {
                record.geometry.insert(key.into(), value);
            }
        }
        legacy = record;
        &legacy
    };
    let meshes = meshes(tool, &project.tool_library);
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for point in meshes.iter().flat_map(|m| &m.vertices) {
        for i in 0..3 {
            min[i] = min[i].min(point[i]);
            max[i] = max[i].max(point[i]);
        }
    }
    Ok(PlaybackTool {
        library_id: selected.map(|t| t.id),
        number: selected.map(|t| t.post.number),
        name: tool.name.clone(),
        cutting_diameter: project.operation_tool(op)?.diameter,
        shaft_diameter: tool.dimension("shaft_diameter"),
        holder_start: tool.holder.map(|_| tool.dimension("stickout")),
        meshes,
        min,
        max,
    })
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct Dimension {
    pub key: String,
    pub label: String,
    pub value_mm: f64,
    pub start: [f64; 3],
    pub end: [f64; 3],
}
/// Measurement anchors share the assembly's tip-at-zero, positive-Z convention.
/// They illustrate supplied dimensions and do not replace collision geometry.
pub fn dimensions(tool: &LibraryTool) -> Vec<Dimension> {
    let radius = tool
        .dimension("diameter")
        .max(tool.dimension("body_diameter"))
        / 2.;
    let flute = tool.dimension("flute_length");
    let mut result = Vec::new();
    for spec in tool.kind.geometry().into_iter().filter(|p| p.unit == "mm") {
        let key = spec.key;
        let Some(value) = tool
            .geometry
            .get(key)
            .copied()
            .filter(|v| v.is_finite() && *v > 0.)
        else {
            continue;
        };
        let (start, end) = if key.contains("diameter") {
            let z = if key == "shaft_diameter" {
                flute + (tool.dimension("overall_length") - flute) / 2.
            } else if key == "stylus_diameter" {
                value / 2.
            } else if key == "body_diameter" {
                (tool.dimension("stylus_length") + tool.dimension("overall_length")) / 2.
            } else if key == "tip_diameter" {
                0.
            } else {
                flute / 2.
            };
            ([-value / 2., 0., z], [value / 2., 0., z])
        } else {
            ([radius, 0., 0.], [radius, 0., value])
        };
        result.push(Dimension {
            key: key.into(),
            label: spec.label.into(),
            value_mm: value,
            start,
            end,
        });
    }
    result
}

// Holder sections start at the clamping face. Probe sections start at the body.
fn body_profile(
    tool: &LibraryTool,
    start: f64,
    length: f64,
    radius: f64,
    rings: &mut Vec<(f64, f64, bool)>,
) {
    let mut z = start;
    let end = start + length;
    for section in tool.shaft.iter().take(64) {
        if z >= end {
            break;
        }
        rings.push((z, section.lower_diameter.clamp(0.001, 100000.) / 2., false));
        z = (z + section.height.clamp(0.001, 100000.)).min(end);
        rings.push((z, section.upper_diameter.clamp(0.001, 100000.) / 2., false));
    }
    if z < end {
        rings.extend([(z, radius, false), (end, radius, false)]);
    }
}

pub fn assembly(tool: &LibraryTool, library: &ToolLibrary) -> Vec<([[f64; 3]; 3], bool)> {
    let finite = |v: f64, default: f64| {
        if v.is_finite() && (0.001..=100000.0).contains(&v) {
            v
        } else {
            default
        }
    };
    let length = finite(tool.dimension("overall_length"), 60.0);
    let diameter = finite(
        tool.dimension("diameter"),
        finite(
            tool.dimension("body_diameter"),
            finite(tool.dimension("body_width"), 20.0),
        ),
    );
    let flute = finite(tool.dimension("flute_length"), length * 0.4).min(length);
    let shaft = finite(tool.dimension("shaft_diameter"), diameter * 0.65);
    let mut rings = Vec::<(f64, f64, bool)>::new();
    use ToolKind::*;
    match tool.kind {
        BallEndMill => {
            for i in 0..=8 {
                let a = i as f64 / 8.0 * std::f64::consts::FRAC_PI_2;
                rings.push((
                    diameter / 2.0 * (1.0 - a.cos()),
                    diameter / 2.0 * a.sin(),
                    true,
                ));
            }
            rings.extend([
                (flute, diameter / 2.0, true),
                (flute, shaft / 2.0, false),
                (length, shaft / 2.0, false),
            ]);
        }
        BullNoseEndMill | RadiusMill => {
            let r = finite(tool.dimension("corner_radius"), diameter / 8.0).min(diameter / 2.0);
            for i in 0..=6 {
                let a = i as f64 / 6.0 * std::f64::consts::FRAC_PI_2;
                rings.push((r * (1.0 - a.cos()), diameter / 2.0 - r + r * a.sin(), true));
            }
            rings.extend([
                (flute, diameter / 2.0, true),
                (flute, shaft / 2.0, false),
                (length, shaft / 2.0, false),
            ]);
        }
        LollipopMill => {
            for i in 0..=12 {
                let a = i as f64 / 12.0 * std::f64::consts::PI;
                rings.push((
                    diameter / 2.0 * (1.0 - a.cos()),
                    (diameter / 2.0 * a.sin()).max(0.01),
                    true,
                ));
            }
            let neck = finite(tool.dimension("neck_diameter"), diameter * 0.4);
            rings.extend([
                (diameter, neck / 2.0, false),
                (flute.max(diameter), neck / 2.0, false),
                (length, shaft / 2.0, false),
            ]);
        }
        ThreadMill | TapLeft | TapRight => {
            let pitch = finite(tool.dimension("thread_pitch"), 1.);
            let neck = finite(tool.dimension("neck_diameter"), shaft / 2.);
            let tooth = if matches!(tool.kind, TapLeft | TapRight) {
                (diameter - tool.dimension("minor_diameter")) / 2.
            } else {
                finite(tool.dimension("tooth_height"), 0.5)
            }
            .clamp(0.001, diameter / 2.);
            let count = (flute / pitch).floor().clamp(1., 128.) as usize;
            for i in 0..count {
                let z = i as f64 * pitch;
                rings.extend([
                    (z, diameter / 2. - tooth, true),
                    (z + pitch / 2., diameter / 2., true),
                    (z + pitch, diameter / 2. - tooth, true),
                ]);
            }
            rings.extend([(flute, neck / 2., false), (length, shaft / 2., false)]);
        }
        ChamferMill | Countersink => {
            let tip = tool.dimension("tip_diameter").max(0.);
            let angle = tool.dimension("included_angle").to_radians() / 2.;
            let cone = ((diameter - tip) / 2. / angle.tan()).min(flute);
            let r = tip / 2. + cone * angle.tan();
            rings.extend([
                (0., tip / 2., true),
                (cone, r, true),
                (flute, r, false),
                (flute, shaft / 2., false),
                (length, shaft / 2., false),
            ]);
        }
        TaperedMill | DovetailMill => {
            let tip = finite(
                tool.dimension("tip_diameter"),
                if tool.kind == DovetailMill {
                    diameter
                } else {
                    0.1
                },
            );
            let top = if tool.kind == DovetailMill {
                finite(tool.dimension("neck_diameter"), shaft)
            } else {
                diameter
            };
            rings.extend([
                (0.0, tip / 2.0, true),
                (flute, top / 2.0, true),
                (flute, shaft / 2.0, false),
                (length, shaft / 2.0, false),
            ]);
        }
        CenterDrill => {
            let pilot = finite(tool.dimension("pilot_diameter"), 2.);
            let pilot_length = finite(tool.dimension("pilot_length"), 3.);
            let point = (pilot / 2. / (tool.dimension("point_angle").to_radians() / 2.).tan())
                .min(pilot_length);
            let shoulder = (pilot_length
                + (diameter - pilot)
                    / 2.
                    / (tool.dimension("included_angle").to_radians() / 2.).tan())
            .min(flute);
            rings.extend([
                (0., 0.01, true),
                (point, pilot / 2., true),
                (pilot_length, pilot / 2., true),
                (shoulder, diameter / 2., true),
                (flute, diameter / 2., true),
                (flute, shaft / 2., false),
                (length, shaft / 2., false),
            ]);
        }
        Counterbore => {
            let pilot = finite(tool.dimension("pilot_diameter"), 2.);
            let pilot_length = finite(tool.dimension("pilot_length"), 3.).min(flute);
            rings.extend([
                (0., pilot / 2., true),
                (pilot_length, pilot / 2., true),
                (pilot_length, diameter / 2., true),
                (flute, diameter / 2., true),
                (flute, shaft / 2., false),
                (length, shaft / 2., false),
            ]);
        }
        Drill | SpotDrill => rings.extend([
            (0.0, 0.01, true),
            (
                (diameter / 2. / (tool.dimension("point_angle").to_radians() / 2.).tan())
                    .min(flute),
                diameter / 2.0,
                true,
            ),
            (flute, diameter / 2.0, true),
            (flute, shaft / 2.0, false),
            (length, shaft / 2.0, false),
        ]),
        BarrelMill | LensMill | OvalMill | TaperBarrelMill => {
            for i in 0..=10 {
                let t = i as f64 / 10.0;
                rings.push((
                    flute * t,
                    diameter / 2.0 * (0.55 + 0.45 * (t * std::f64::consts::PI).sin()),
                    true,
                ));
            }
            rings.extend([(flute, shaft / 2.0, false), (length, shaft / 2.0, false)]);
        }
        PrintingHead | Laser | Plasma | Waterjet => {
            let nozzle = finite(
                tool.dimension("nozzle_diameter"),
                finite(tool.dimension("orifice_diameter"), 1.0),
            );
            rings.extend([
                (0.0, nozzle / 2.0, true),
                (length * 0.18, diameter * 0.25, true),
                (length * 0.3, diameter / 2.0, false),
                (length * 0.85, diameter / 2.0, false),
                (length, diameter * 0.3, false),
            ]);
        }
        Holder => {
            let bore = finite(tool.dimension("bore_diameter"), 6.) / 2.;
            let depth = finite(tool.dimension("clamping_length"), 25.).min(length);
            rings.extend([(depth, bore, false), (0., bore, false)]);
            body_profile(tool, 0., length, diameter / 2., &mut rings);
        }
        Probe => {
            let ball = finite(tool.dimension("stylus_diameter"), 3.0);
            let stylus = finite(tool.dimension("stylus_length"), 30.)
                .max(ball)
                .min(length);
            for i in 0..=8 {
                let a = i as f64 / 8.0 * std::f64::consts::PI;
                rings.push((
                    ball / 2.0 * (1.0 - a.cos()),
                    (ball / 2.0 * a.sin()).max(0.01),
                    true,
                ));
            }
            rings.extend([(ball, ball * 0.15, false), (stylus, ball * 0.15, false)]);
            body_profile(tool, stylus, length - stylus, diameter / 2., &mut rings);
        }
        SlotMill => {
            let width = finite(tool.dimension("cutting_width"), 2.0);
            let neck = finite(tool.dimension("neck_diameter"), shaft / 2.0);
            rings.extend([
                (0.0, diameter / 2.0, true),
                (width, diameter / 2.0, true),
                (width, neck / 2.0, false),
                (flute, neck / 2.0, false),
                (length, shaft / 2.0, false),
            ]);
        }
        GrindingWheel => {
            let width = finite(tool.dimension("wheel_width"), 20.0);
            rings.extend([
                (0.0, diameter / 2.0, true),
                (width, diameter / 2.0, true),
                (width, diameter * 0.1, false),
                (length, diameter * 0.1, false),
            ]);
        }
        _ => rings.extend([
            (0.0, diameter / 2.0, true),
            (flute, diameter / 2.0, true),
            (flute, shaft / 2.0, false),
            (length, shaft / 2.0, false),
        ]),
    }
    if !tool.shaft.is_empty() && !matches!(tool.kind, Holder | Probe) {
        rings.retain(|(z, _, _)| *z <= flute);
        let mut z = flute;
        for section in &tool.shaft {
            rings.push((z, finite(section.lower_diameter, 6.0) / 2.0, false));
            z += finite(section.height, 5.0);
            rings.push((z, finite(section.upper_diameter, 6.0) / 2.0, false));
        }
    }
    if let Some(holder) = tool.holder.and_then(|id| library.get(id).ok()) {
        let z = if tool.kind == Probe {
            length
        } else {
            finite(tool.dimension("stickout"), length * 0.7)
        };
        // Terminate the visible shank at the holder face without doubling back.
        if let Some(i) = rings.iter().position(|ring| ring.0 > z) {
            if i > 0 {
                let (low, r0, _) = rings[i - 1];
                let (high, r1, _) = rings[i];
                let radius = r0 + (r1 - r0) * (z - low) / (high - low);
                rings.truncate(i);
                rings.push((z, radius, false));
            }
        }
        if let Some(&(_, radius, _)) = rings.last() {
            rings.push((z, radius, false));
        }
        let r = finite(holder.dimension("body_diameter"), 30.0) / 2.0;
        let h = finite(holder.dimension("overall_length"), 60.0);
        body_profile(holder, z, h, r, &mut rings);
    }
    surface_triangles(&rings)
}

// Close both ends, including the annular shoulders between adjacent rings.
fn surface_triangles(rings: &[(f64, f64, bool)]) -> Vec<([[f64; 3]; 3], bool)> {
    let mut result = Vec::new();
    let point = |ring: (f64, f64, bool), i: usize| {
        let angle = i as f64 / 32.0 * std::f64::consts::TAU;
        [ring.1 * angle.cos(), ring.1 * angle.sin(), ring.0]
    };
    for pair in rings.windows(2) {
        for i in 0..32 {
            let a = point(pair[0], i);
            let b = point(pair[0], i + 1);
            let c = point(pair[1], i + 1);
            let d = point(pair[1], i);
            result.push(([a, b, c], pair[1].2));
            result.push(([a, c, d], pair[1].2));
        }
    }
    for (index, ring) in [rings.first(), rings.last()].into_iter().enumerate() {
        if let Some(ring) = ring {
            for i in 0..32 {
                let center = [0.0, 0.0, ring.0];
                let a = point(*ring, i);
                let b = point(*ring, i + 1);
                result.push((
                    if index == 0 {
                        [center, b, a]
                    } else {
                        [center, a, b]
                    },
                    ring.2,
                ));
            }
        }
    }
    result.retain(|(triangle, _)| {
        crate::import::normal(*triangle)
            .iter()
            .map(|v| v * v)
            .sum::<f64>()
            > 1e-20
    });
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_desktop_tool_kind_has_a_finite_shared_preview() {
        for kind in ToolKind::ALL {
            let tool = LibraryTool::new(1, 1, kind);
            let library = ToolLibrary {
                tools: vec![tool.clone()],
            };
            let triangles = assembly(&tool, &library);
            assert!(!triangles.is_empty(), "{kind:?}");
            assert!(triangles.len() < 5000);
            assert!(triangles
                .iter()
                .flat_map(|(t, _)| t.iter().flatten())
                .all(|v| v.is_finite()));
        }
    }
    #[test]
    fn revolved_tool_is_closed_at_both_ends_and_pointed_tips() {
        for rings in [
            vec![
                (0.0, 3.0, true),
                (20.0, 3.0, true),
                (20.0, 2.0, false),
                (60.0, 2.0, false),
            ],
            vec![(0.0, 0.0, true), (3.0, 3.0, true), (60.0, 3.0, false)],
        ] {
            let mut edges = std::collections::BTreeMap::new();
            for (triangle, _) in surface_triangles(&rings) {
                let v = triangle.map(|p| p.map(|x| (x * 1e8).round() as i64));
                for (a, b) in [(v[0], v[1]), (v[1], v[2]), (v[2], v[0])] {
                    *edges
                        .entry(if a < b { (a, b) } else { (b, a) })
                        .or_insert(0) += 1;
                }
            }
            assert!(
                edges.values().all(|count| *count == 2),
                "Tool surface has open boundary edges"
            );
        }
    }
}
