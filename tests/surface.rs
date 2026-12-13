use opensourcecam::{
    cam::{self, Motion},
    import::{Geometry, Mesh, Part, SourceFormat, Units},
    machining::{self, PlanOptions},
    model::{Project, Strategy},
    post, surface,
    tool_library::ToolKind,
};
use std::sync::{atomic::AtomicBool, Arc};

fn wedge() -> Project {
    let mesh = Mesh {
        vertices: vec![
            [0., 0., 0.],
            [8., 0., 0.],
            [8., 6., 0.],
            [0., 6., 0.],
            [0., 0., 2.],
            [8., 0., 6.],
            [8., 6., 6.],
            [0., 6., 2.],
        ],
        triangles: vec![
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
        ],
    };
    let part = Part {
        rotation: [0.; 3],
        geometry: Arc::new(Geometry {
            bodies: Vec::new(),
            removed_degenerate_triangles: 0,
            source_name: "ramp.obj".into(),
            format: SourceFormat::Obj,
            mesh,
            cad_source: None,
        }),
        units: Units::Millimetres,
        offset: [0.; 3],
        visible: true,
    };
    let mut project = Project::from_part(part).unwrap();
    project.ensure_tool_library();
    project.tool_library.tools[0]
        .geometry
        .insert("diameter".into(), 2.);
    project
}
fn plan(ball: bool) -> Project {
    let mut p = wedge();
    if ball {
        p.tool_library.tools[0].kind = ToolKind::BallEndMill;
    }
    surface::from_stock(
        &p,
        &PlanOptions {
            xy_margin: 2.,
            top_allowance: 1.,
            backing: 1.,
            ..Default::default()
        },
        &AtomicBool::new(false),
    )
    .unwrap()
    .project
}

#[test]
fn ramp_roughs_then_finishes_with_real_xyz_and_safe_travel() {
    for ball in [false, true] {
        let p = plan(ball);
        let path = cam::generate(&p).unwrap();
        assert_eq!(p.operations.len(), 2);
        assert!(p.operations.iter().all(|o| o.model_link.is_some()));
        assert!(path.moves.iter().any(|m| m.operation == 1
            && m.motion == Motion::Cut
            && (m.from.z - m.to.z).abs() > 0.01));
        for m in &path.moves {
            if m.motion == Motion::Rapid && (m.from.x != m.to.x || m.from.y != m.to.y) {
                assert_eq!(m.from.z, p.clearance);
                assert_eq!(m.to.z, p.clearance);
            }
            if m.motion == Motion::Cut {
                // Dense points on the analytic ramp, against each swept cutter.
                let r = p
                    .operation_tool(&p.operations[m.operation])
                    .unwrap()
                    .diameter
                    / 2.;
                for k in 0..=8 {
                    let t = k as f64 / 8.;
                    let round = |v: f64| (v * 10000.).round() / 10000.;
                    let x = round(m.from.x) + t * (round(m.to.x) - round(m.from.x));
                    let y = round(m.from.y) + t * (round(m.to.y) - round(m.from.y));
                    let z = round(m.from.z) + t * (round(m.to.z) - round(m.from.z));
                    for ix in 0..=16 {
                        for iy in 0..=12 {
                            let px = 2. + ix as f64 * 0.5;
                            let py = 2. + iy as f64 * 0.5;
                            let d = (x - px).hypot(y - py);
                            if d <= r {
                                let profile = if ball {
                                    r - (r * r - d * d).max(0.).sqrt()
                                } else {
                                    0.
                                };
                                let target = -5. + 0.5 * (px - 2.);
                                assert!(
                                    z + profile >= target - 0.00001,
                                    "cutter below ramp: {z} + {profile} < {target}"
                                );
                            }
                        }
                    }
                }
            }
        }
        let nc = post::gcode(&p).unwrap();
        assert!(nc.contains("G1"));
    }
}

#[test]
fn surface_finishes_cap_downward_z_feed_in_generated_and_posted_moves() {
    for strategy in [
        Strategy::ParallelFinish,
        Strategy::CrossFinish,
        Strategy::RadialFinish,
        Strategy::WaterlineFinish,
    ] {
        check_plunge_limit(finish_job(strategy, false));
    }
}

fn check_plunge_limit(mut p: Project) {
    let cutting_feed = 600.;
    let plunge_feed = 60.;
    p.operations[1].settings.feed = Some(cutting_feed);
    p.operations[1].settings.plunge = Some(plunge_feed);
    p.post.motion_output = Some(post::MotionOutput::Linear);

    let path = cam::generate(&p).unwrap();
    let mut descending = 0;
    for m in path
        .moves
        .iter()
        .filter(|m| m.operation == 1 && m.motion == Motion::Cut)
    {
        let dz = m.from.z - m.to.z;
        if dz > 1e-7 {
            descending += 1;
            assert!(m.feed * dz / m.from.distance(m.to) <= plunge_feed + 1e-8);
        }
    }
    assert!(
        descending > 0,
        "wedge must exercise descending finishing moves"
    );

    // Reconstruct the controller's linear moves from the rounded XYZ/F words.
    let nc = post::gcode(&p).unwrap();
    let mut position = [0_f64; 3];
    let mut finishing = false;
    let mut posted_descending = 0;
    for line in nc.lines() {
        if line.starts_with("(Operation 2:") {
            finishing = true;
        }
        let mut words = line.split_whitespace();
        let kind = words.next();
        if !matches!(kind, Some("G0" | "G1")) {
            continue;
        }
        let mut end = position;
        let mut feed = 0.;
        for word in words {
            match &word[..1] {
                "X" => end[0] = word[1..].parse().unwrap(),
                "Y" => end[1] = word[1..].parse().unwrap(),
                "Z" => end[2] = word[1..].parse().unwrap(),
                "F" => feed = word[1..].parse().unwrap(),
                _ => {}
            }
        }
        let dz = position[2] - end[2];
        let xy = (position[0] - end[0]).hypot(position[1] - end[1]);
        if finishing && kind == Some("G1") && dz > 0. {
            posted_descending += 1;
            let axial = feed * dz / xy.hypot(dz);
            assert!(
                axial <= plunge_feed + 1e-8,
                "rounded finishing move exceeds plunge feed: {line}, axial {axial}"
            );
        }
        position = end;
    }
    assert!(posted_descending > 0);
}

#[test]
fn rejects_missing_roughing_open_mesh_stale_model_and_invalid_grid() {
    let p = plan(false);
    let mut bad = p.clone();
    bad.operations[0].enabled = false;
    assert!(cam::generate(&bad).unwrap_err().contains("earlier enabled"));
    let mut bad = p.clone();
    bad.part.as_mut().unwrap().offset[0] += 0.1;
    assert!(cam::generate(&bad)
        .unwrap_err()
        .contains("placement changed"));
    let mut bad = p.clone();
    bad.operations[0].settings.surface_step = Some(0.001);
    assert!(cam::generate(&bad).unwrap_err().contains("grid step"));
    let mut bad = p.clone();
    Arc::make_mut(&mut bad.part.as_mut().unwrap().geometry)
        .mesh
        .triangles
        .pop();
    for op in &mut bad.operations {
        machining::link(op, bad.part.as_ref().unwrap());
    }
    assert!(cam::generate(&bad).is_err());
    assert!(surface::from_stock(&wedge(), &Default::default(), &AtomicBool::new(true)).is_err());
}

#[test]
fn grid_refinement_reduces_retained_height_and_persists() {
    let mut p = plan(false);
    let coarse = cam::generate(&p).unwrap();
    for op in &mut p.operations {
        op.settings.surface_step = Some(0.25);
    }
    let fine = cam::generate(&p).unwrap();
    assert!(fine.moves.len() > coarse.moves.len());
    let json = serde_json::to_string(&p).unwrap();
    let restored: Project = serde_json::from_str(&json).unwrap();
    assert_eq!(p, restored);
    assert_eq!(restored.operations[1].strategy, Strategy::ParallelFinish);
}

#[test]
fn narrow_peak_between_grid_centres_survives_the_complete_swept_path() {
    let mut p = wedge();
    let mesh = &mut Arc::make_mut(&mut p.part.as_mut().unwrap().geometry).mesh;
    *mesh = Mesh {
        vertices: vec![
            [0., 0., 0.],
            [8., 0., 0.],
            [8., 6., 0.],
            [0., 6., 0.],
            [3.13, 2.17, 5.],
        ],
        triangles: vec![
            [0, 2, 1],
            [0, 3, 2],
            [0, 1, 4],
            [1, 2, 4],
            [2, 3, 4],
            [3, 0, 4],
        ],
    };
    let p = surface::from_stock(&p, &Default::default(), &AtomicBool::new(false))
        .unwrap()
        .project;
    let peak = p.part.as_ref().unwrap().point([3.13, 2.17, 5.]);
    let path = cam::generate(&p).unwrap();
    for m in path.moves.iter().filter(|m| m.motion == Motion::Cut) {
        for i in 0..=64 {
            let t = i as f64 / 64.;
            let x = m.from.x + t * (m.to.x - m.from.x);
            let y = m.from.y + t * (m.to.y - m.from.y);
            let z = m.from.z + t * (m.to.z - m.from.z);
            if (x - peak[0]).hypot(y - peak[1]) < 1. {
                assert!(z >= peak[2]);
            }
        }
    }
}

#[test]
fn invalid_reach_bounds_and_excessive_grid_never_generate() {
    let p = plan(false);
    let mut bad = p.clone();
    bad.stock.width = 9.;
    assert!(cam::generate(&bad).is_err());
    let mut bad = p.clone();
    bad.tool_library.tools[0]
        .geometry
        .insert("flute_length".into(), 1.);
    assert!(cam::generate(&bad).is_err());
    let mut bad = p.clone();
    bad.stock.width = 200.;
    bad.stock.height = 200.;
    for op in &mut bad.operations {
        op.width = 200.;
        op.height = 200.;
        op.settings.surface_step = Some(0.05);
        machining::link(op, bad.part.as_ref().unwrap());
    }
    assert!(cam::generate(&bad).unwrap_err().contains("grid exceeds"));
}

#[test]
fn curved_model_ball_paths_produce_a_bounded_stock_preview() {
    let part = opensourcecam::import::import_file(
        std::path::Path::new("examples/models/curved-surface.obj"),
        Units::Millimetres,
    )
    .unwrap();
    let mut p = Project::from_part(part).unwrap();
    p.ensure_tool_library();
    p.tool_library.tools[0].kind = ToolKind::BallEndMill;
    let p = surface::from_stock(&p, &Default::default(), &AtomicBool::new(false))
        .unwrap()
        .project;
    let path = cam::generate(&p).unwrap();
    let simulation =
        opensourcecam::stock::simulate(&p, &path, 1., 128, &AtomicBool::new(false)).unwrap();
    assert!(simulation.summary.removed_volume_mm3 > 0.);
    assert!(simulation.summary.sampled_gouge_mm3.is_none());
    assert!(simulation.geometry.mesh.triangles.len() <= 100000);
}

#[test]
fn offset_roughing_clears_top_down_and_stays_down_between_connected_contours() {
    let mut p = plan(false);
    p.operations.truncate(1);
    let op = &p.operations[0];
    let tool = p.operation_tool(op).unwrap();
    let layers = ((op.depth - op.settings.axial_allowance) / tool.step_down).ceil() as usize;
    let path = cam::generate(&p).unwrap();
    let lifts = path
        .moves
        .iter()
        .filter(|m| m.motion == Motion::Rapid && m.from.z < 0. && m.to.z > 0.)
        .count();
    assert!(
        lifts <= layers + 1,
        "Connected roughing regions must not lift at every row: {lifts} lifts, {layers} levels"
    );
    let mut last = 0.;
    let mut across_y = false;
    for m in path.moves.iter().filter(|m| m.motion == Motion::Cut) {
        assert!(
            (m.from.z - m.to.z).abs() < 1e-9,
            "Roughing cuts must stay at constant Z"
        );
        assert!(
            m.to.z <= last + 1e-7,
            "Roughing must descend through the blank"
        );
        last = m.to.z;
        across_y |= (m.to.y - m.from.y).abs() > tool.diameter;
    }
    assert!(
        across_y,
        "Offset clearing must wrap the region instead of using independent X rasters"
    );
}

#[test]
fn fine_finishing_uses_model_hierarchy_instead_of_whole_blank_grid() {
    let mut p = plan(true);
    p.stock.width = 100.;
    p.stock.height = 20.;
    // This represents 800,000 cells under the old grid implementation.
    // Call the shared generator with roughing kept inexpensive using its independent coarse grid.
    p.operations[0].settings.surface_step = Some(2.);
    p.operations[1].settings.surface_step = Some(0.05);
    p.operations[1].settings.step_over_percent = Some(50.);
    for op in &mut p.operations {
        op.width = 100.;
        op.height = 20.;
        if let Some(part) = &p.part {
            machining::link(op, part);
        }
    }
    let path = cam::generate(&p).unwrap();
    assert!(path.moves.iter().any(|m| m.operation == 1));
}

#[test]
fn parallel_finishing_trims_stock_margins_to_actual_tool_reach() {
    let p = surface::from_stock(
        &wedge(),
        &PlanOptions {
            xy_margin: 15.,
            top_allowance: 1.,
            backing: 1.,
            ..Default::default()
        },
        &AtomicBool::new(false),
    )
    .unwrap()
    .project;
    let bounds = p.part.as_ref().unwrap().bounds();
    let tool = p.operation_tool(&p.operations[1]).unwrap();
    let furthest = tool.diameter / 2. + 0.5003;
    let path = cam::generate(&p).unwrap();
    let cuts: Vec<_> = path
        .moves
        .iter()
        .filter(|m| m.operation == 1 && m.motion == Motion::Cut)
        .collect();
    assert!(!cuts.is_empty());
    assert!(cuts.iter().any(|m| (m.from.z - m.to.z).abs() > 0.1));
    for cut in &cuts {
        for point in [cut.from, cut.to] {
            assert!(point.y >= bounds.min[1] - furthest && point.y <= bounds.max[1] + furthest);
            assert!(
                point.x >= bounds.min[0] - furthest - 3.
                    && point.x <= bounds.max[0] + furthest + 3.
            );
        }
    }
    let covered_rows = cuts
        .iter()
        .filter(|m| {
            m.from.x < bounds.min[0] && m.to.x >= bounds.min[0]
                || m.from.x > bounds.max[0] && m.to.x <= bounds.max[0]
        })
        .count();
    assert!(
        covered_rows >= 20,
        "The trimmed path must still reach the model at the programmed stepover"
    );
}

fn finish_job(strategy: Strategy, ball: bool) -> Project {
    let mut p = wedge();
    if ball {
        p.tool_library.tools[0].kind = ToolKind::BallEndMill;
    }
    let options = PlanOptions {
        xy_margin: 2.,
        top_allowance: 1.,
        backing: 1.,
        surface_finish: strategy,
        surface_angle: (strategy != Strategy::WaterlineFinish).then_some(31.),
        ..Default::default()
    };
    let p = surface::from_stock(&p, &options, &AtomicBool::new(false))
        .unwrap()
        .project;
    assert_eq!(p.operations[1].strategy, strategy);
    assert_eq!(
        Project::from_json(&serde_json::to_vec(&p).unwrap()).unwrap(),
        p
    );
    p
}

#[test]
fn angled_cross_and_radial_scans_follow_the_requested_geometry() {
    use opensourcecam::operation::Raster;
    for strategy in [
        Strategy::ParallelFinish,
        Strategy::CrossFinish,
        Strategy::RadialFinish,
    ] {
        let mut p = finish_job(strategy, false);
        p.operations[1].settings.raster = Raster::PositiveX;
        let path = cam::generate(&p).unwrap();
        let (s, c) = 31_f64.to_radians().sin_cos();
        let mut families = [0; 2];
        let mut diameters = Vec::new();
        for m in path
            .moves
            .iter()
            .filter(|m| m.operation == 1 && m.motion == Motion::Cut)
        {
            let dx = m.to.x - m.from.x;
            let dy = m.to.y - m.from.y;
            let len = dx.hypot(dy);
            if len < 1e-7 {
                continue;
            }
            let u = (dx * c + dy * s) / len;
            let v = (dy * c - dx * s) / len;
            if strategy == Strategy::RadialFinish {
                assert!(((m.from.x - 6.) * dy - (m.from.y - 5.) * dx).abs() < 1e-7);
                let angle = v.atan2(u);
                if diameters
                    .last()
                    .is_none_or(|a: &f64| (a - angle).abs() > 1e-6)
                {
                    diameters.push(angle);
                }
            } else if (u - 1.).abs() < 1e-8 {
                families[0] += 1;
            } else {
                assert!((v - 1.).abs() < 1e-8);
                families[1] += 1;
            }
        }
        if strategy == Strategy::RadialFinish {
            assert!(diameters.len() > 40);
            assert!(diameters[0].abs() < 1e-7);
            assert!(diameters
                .windows(2)
                .all(|pair| pair[1] > pair[0] && (pair[1] - pair[0]) * 5. <= 0.250001));
        } else {
            assert!(families[0] > 0);
            assert_eq!(families[1] > 0, strategy == Strategy::CrossFinish);
        }
    }
}

#[test]
fn new_finishes_protect_the_inclined_face_after_nc_rounding() {
    for strategy in [
        Strategy::CrossFinish,
        Strategy::RadialFinish,
        Strategy::WaterlineFinish,
    ] {
        for ball in [false, true] {
            let mut p = finish_job(strategy, ball);
            p.operations[1].settings.axial_allowance = 0.07;
            let path = cam::generate(&p).unwrap();
            let mut levels = Vec::new();
            for m in path
                .moves
                .iter()
                .filter(|m| m.operation == 1 && m.motion == Motion::Cut)
            {
                let dz = m.from.z - m.to.z;
                let tool = p.operation_tool(&p.operations[1]).unwrap();
                assert!(m.feed * dz / m.from.distance(m.to) <= tool.plunge + 1e-7);
                if strategy == Strategy::WaterlineFinish
                    && dz.abs() < 1e-9
                    && levels
                        .last()
                        .is_none_or(|z: &f64| (z - m.to.z).abs() > 1e-7)
                {
                    levels.push(m.to.z);
                }
                // Independent check in work coordinates against samples on the
                // actual wedge, including the edges and the cutter's equator.
                for k in 0..=8 {
                    let t = k as f64 / 8.;
                    let pos = |a: f64, b: f64| {
                        ((a * 1e4).round() * (1. - t) + (b * 1e4).round() * t) / 1e4
                    };
                    let x = pos(m.from.x, m.to.x);
                    let y = pos(m.from.y, m.to.y);
                    let z = pos(m.from.z, m.to.z);
                    for i in 0..=64 {
                        let px = 2. + i as f64 / 8.;
                        let d = (x - px).hypot(y - y.clamp(2., 8.));
                        if d <= 1. {
                            let profile = if ball { 1. - (1. - d * d).sqrt() } else { 0. };
                            assert!(
                                z + profile >= -5. + (px - 2.) * 0.5 + 0.07 - 1e-6,
                                "{strategy:?} ball={ball} at {x},{y},{z}"
                            );
                        }
                    }
                }
            }
            if strategy == Strategy::WaterlineFinish {
                assert_eq!(levels.len(), 30);
                assert!(levels.windows(2).all(|z| (z[0] - z[1] - 0.2).abs() < 1e-8));
                assert!((levels[29] + 7. - 0.07 - 0.0002).abs() < 1e-7);
            }
            assert!(post::gcode(&p).unwrap().contains("G1"));
        }
    }
}

#[test]
fn finishing_rejects_bad_planner_inputs_missing_preparation_and_excessive_work() {
    let mut options = PlanOptions {
        surface_finish: Strategy::Pocket,
        ..Default::default()
    };
    let cancel = AtomicBool::new(false);
    assert!(surface::from_stock(&wedge(), &options, &cancel).is_err());
    options.surface_finish = Strategy::CrossFinish;
    options.surface_angle = Some(f64::NAN);
    assert!(surface::from_stock(&wedge(), &options, &cancel).is_err());
    for strategy in [
        Strategy::CrossFinish,
        Strategy::RadialFinish,
        Strategy::WaterlineFinish,
    ] {
        let mut p = finish_job(strategy, false);
        p.operations[0].enabled = false;
        assert!(post::gcode(&p).unwrap_err().contains("earlier enabled"));
        p.operations[0].enabled = true;
        p.operations[1].settings.surface_angle = Some(361.);
        assert!(cam::generate(&p).is_err());
        p.operations[1].settings.surface_angle = None;
        p.operations[1].settings.step_down = Some(0.001);
        assert!(cam::generate(&p).is_err());
    }
}

#[test]
fn full_turns_preserve_the_same_scan_lines_and_nc() {
    for strategy in [
        Strategy::ParallelFinish,
        Strategy::CrossFinish,
        Strategy::RadialFinish,
    ] {
        let mut p = finish_job(strategy, false);
        p.operations[1].settings.surface_angle = None;
        let reference = post::gcode(&p).unwrap();
        for angle in [-360., 360.] {
            p.operations[1].settings.surface_angle = Some(angle);
            let rotated = post::gcode(&p).unwrap();
            assert!(
                reference == rotated,
                "{strategy:?}, {angle} degrees changed the NC"
            );
        }
    }
}
