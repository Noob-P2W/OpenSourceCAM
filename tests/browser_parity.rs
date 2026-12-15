use opensourcecam::{
    commands::{self, Command},
    import::{self, Units},
    machining::PlanOptions,
    model::Project,
    process::Process,
    session::{Edit, Session},
    tool_library::ToolKind,
};
use std::path::Path;

fn part() -> import::Part {
    import::import_file(Path::new("examples/models/mount.stl"), Units::Millimetres).unwrap()
}

#[test]
fn browser_import_preserves_the_selected_desktop_process() {
    for process in Process::ALL {
        let mut session = Session::new(Project::default());
        session.apply(Edit::NewProject { process }).unwrap();
        session.apply(Edit::ImportPart { part: part() }).unwrap();
        let project = session.project();
        assert_eq!(project.process, process);
        assert!(project.operations.is_empty());
        assert!(project.part.is_some());
        opensourcecam::cam::validate_setup(project).unwrap();
        if process != Process::Milling {
            assert!(session.run(Command::PlanSurface).is_err());
        }
        let saved = session.json().unwrap();
        assert_eq!(
            Project::from_json(saved.as_bytes()).unwrap().process,
            process
        );
    }
}

#[test]
fn tool_management_is_undoable_and_protects_operation_assignments() {
    let mut session = Session::new(Project::new_for_process(Process::Milling));
    session
        .apply(Edit::AddLibraryTool {
            tool_kind: ToolKind::FlatEndMill,
        })
        .unwrap();
    let id = session.project().active_tool.unwrap();
    session.apply(Edit::AddPreset { tool_id: id }).unwrap();
    assert_eq!(session.project().active_preset, Some(2));
    session.apply(Edit::AddOperation).unwrap();
    let before = session.json().unwrap();
    assert!(session.apply(Edit::RemoveTool { id }).is_err());
    assert_eq!(session.json().unwrap(), before);
    session.apply(Edit::DuplicateTool { id }).unwrap();
    assert_eq!(session.project().tool_library.tools.len(), 2);
    assert_ne!(
        session.project().tool_library.tools[0].post.number,
        session.project().tool_library.tools[1].post.number
    );
    session.apply(Edit::Undo).unwrap();
    assert_eq!(session.json().unwrap(), before);
    session
        .apply(Edit::AddLibraryTool {
            tool_kind: ToolKind::Holder,
        })
        .unwrap();
    assert_eq!(session.project().active_tool, Some(id));
    session.project().tool_library.validate().unwrap();
}

#[test]
fn explicit_planner_allowances_and_replacement_match_desktop_behavior() {
    let project = Project::from_part(part()).unwrap();
    let before = project.clone();
    let options = PlanOptions {
        xy_margin: 7.,
        top_allowance: 2.,
        backing: 1.,
        ..Default::default()
    };
    let plan = commands::plan_project(&project, Command::PlanSurface, &options).unwrap();
    assert_eq!(project, before);
    assert_eq!(plan.project.stock.width, 94.);
    assert_eq!(plan.project.stock.height, 64.);
    assert_eq!(plan.project.stock.thickness, 15.);
    assert_eq!(plan.project.operations.len(), 2);
    assert!(!plan.notes.is_empty());
    assert!(commands::plan_project(&plan.project, Command::PlanSurface, &options).is_err());
    let replacement = commands::plan_project(
        &plan.project,
        Command::PlanSurface,
        &PlanOptions {
            replace_operations: true,
            ..options
        },
    )
    .unwrap();
    assert_eq!(replacement.project.operations.len(), 2);
    assert!(commands::plan_project(&project, Command::Generate, &Default::default()).is_err());
}

#[test]
fn shared_library_import_remaps_holders_and_preserves_current_assignments() {
    use opensourcecam::tool_library::{LibraryTool, ToolLibrary};
    let mut project = Project::new_for_process(Process::Milling);
    project.ensure_tool_library();
    let active = project.active_tool;
    let mut cutter = LibraryTool::new(10, 10, ToolKind::FlatEndMill);
    let holder = LibraryTool::new(11, 11, ToolKind::Holder);
    cutter.holder = Some(11);
    cutter.post.pocket = Some(10);
    let source = ToolLibrary {
        tools: vec![cutter, holder],
    };
    opensourcecam::tool_library::import_into(&mut project, source, false).unwrap();
    assert_eq!(project.active_tool, active);
    assert_eq!(project.tool_library.tools.len(), 3);
    assert_eq!(
        project.tool_library.tools[1].holder,
        Some(project.tool_library.tools[2].id)
    );
    assert_eq!(project.tool_library.tools[1].post.pocket, None);
    project.tool_library.validate().unwrap();
}

#[test]
fn simulated_stock_obj_roundtrips_through_the_shared_importer() {
    let project = Project::default();
    let path = opensourcecam::post::checked_path(&project).unwrap();
    let simulation = opensourcecam::stock::simulate(
        &project,
        &path,
        0.5,
        32,
        &std::sync::atomic::AtomicBool::new(false),
    )
    .unwrap();
    let data = opensourcecam::stock::obj_data(&simulation).unwrap();
    let part = import::import_bytes(
        Path::new("stock.obj"),
        Units::Millimetres,
        data.as_bytes(),
        &std::sync::atomic::AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(
        part.geometry.mesh.triangles,
        simulation.geometry.mesh.triangles
    );
    assert_eq!(
        part.geometry.mesh.vertices,
        simulation.geometry.mesh.vertices
    );
}

#[test]
fn duplicated_tools_clear_controller_register_bindings() {
    let mut project = Project::new_for_process(Process::Milling);
    project.ensure_tool_library();
    let id = project.active_tool.unwrap();
    let tool = &mut project.tool_library.tools[0];
    tool.post.pocket = Some(1);
    tool.post.length_offset = Some(1);
    tool.post.diameter_offset = Some(1);
    let mut session = Session::new(project);
    session.apply(Edit::DuplicateTool { id }).unwrap();
    let copy = session.project().tool_library.tools.last().unwrap();
    assert_eq!(copy.post.pocket, None);
    assert_eq!(copy.post.length_offset, None);
    assert_eq!(copy.post.diameter_offset, None);
}

#[test]
fn model_links_treat_signed_zero_like_browser_json_roundtrips() {
    use std::sync::Arc;
    let mut p = Project::from_part(part()).unwrap();
    p.ensure_tool_library();
    for v in &mut Arc::make_mut(&mut p.part.as_mut().unwrap().geometry)
        .mesh
        .vertices
    {
        for x in v {
            if *x == 0.0 {
                *x = -0.0;
            }
        }
    }
    let features = opensourcecam::features::recognize(p.part.as_ref().unwrap()).unwrap();
    let pocket = features
        .features
        .iter()
        .find(|f| f.kind == opensourcecam::features::FeatureKind::RectangularPocket)
        .unwrap();
    let mut op = opensourcecam::features::operation(&p, pocket).unwrap();
    op.enabled = true;
    p.operations.push(op);
    let mut roundtrip = p.clone();
    for v in &mut Arc::make_mut(&mut roundtrip.part.as_mut().unwrap().geometry)
        .mesh
        .vertices
    {
        for x in v {
            if *x == 0.0 {
                *x = 0.0;
            }
        }
    }
    assert_eq!(
        opensourcecam::post::gcode(&p).unwrap(),
        opensourcecam::post::gcode(&roundtrip).unwrap()
    );
}

#[test]
fn explicit_rebuild_recovers_after_stock_fit_invalidates_old_model_links() {
    let original = Project::from_part(part()).unwrap();
    let mut plan = commands::plan_project(&original, Command::PlanSurface, &Default::default())
        .unwrap()
        .project;
    plan.part.as_mut().unwrap().offset[0] += 2.0;
    assert!(commands::execute_project(&plan, Command::Export).is_err());
    assert!(commands::plan_project(&plan, Command::PlanSurface, &Default::default()).is_err());
    let rebuilt = commands::plan_project(
        &plan,
        Command::PlanSurface,
        &PlanOptions {
            replace_operations: true,
            ..Default::default()
        },
    )
    .unwrap()
    .project;
    assert_eq!(rebuilt.operations.len(), 2);
    assert!(commands::execute_project(&rebuilt, Command::Export).is_ok());
}

#[test]
fn example_tooling_is_valid_and_additive_without_rebinding_existing_tools() {
    let mut session = Session::new(Project::default());
    session
        .apply(Edit::NewProject {
            process: Process::Milling,
        })
        .unwrap();
    let p = session.project();
    assert_eq!(p.tool_library.tools.len(), 11);
    p.tool_library.validate().unwrap();
    for kind in [
        ToolKind::FlatEndMill,
        ToolKind::BallEndMill,
        ToolKind::FaceMill,
        ToolKind::Drill,
        ToolKind::SpotDrill,
        ToolKind::ChamferMill,
        ToolKind::ThreadMill,
    ] {
        assert!(p.tool_library.tools.iter().any(|t| t.kind == kind));
    }
    let saved = session.json().unwrap();
    Project::from_json(saved.as_bytes()).unwrap();
    let original = p.tool_library.clone();
    let active = p.active_tool;
    session.apply(Edit::AddExampleTools).unwrap();
    assert_eq!(session.project().tool_library.tools.len(), 22);
    assert_eq!(session.project().active_tool, active);
    assert_eq!(&session.project().tool_library.tools[..11], &original.tools);
    session.apply(Edit::Undo).unwrap();
    assert_eq!(session.json().unwrap(), saved);
}

#[test]
fn invalid_tool_does_not_lock_unrelated_library_edits_or_bypass_preflight() {
    use opensourcecam::tool_library::{LibraryTool, ToolLibrary};
    let mut p = Project::default();
    p.ensure_tool_library();
    let cutter = p.active_tool.unwrap();
    let mut holder = LibraryTool::new(77, 77, ToolKind::Holder);
    holder.geometry.insert("bore_diameter".into(), 2.);
    p.tool_library.tools.push(holder);
    let mut session = Session::new(p);
    for edit in [
        Edit::AddLibraryTool {
            tool_kind: ToolKind::Probe,
        },
        Edit::DuplicateTool { id: cutter },
        Edit::AddPreset { tool_id: cutter },
        Edit::AddExampleTools,
    ] {
        session.apply(edit).unwrap();
    }
    assert_eq!(session.project().active_tool, Some(cutter));
    assert_eq!(session.project().tool_library.entry_issues().len(), 1);
    assert!(session.project().tool_library.entry_issues()[&77].contains("clamping"));
    assert!(session.project().tool_library.validate().is_err());
    assert!(session.run(Command::Generate).is_err());
    assert!(session.run(Command::Export).is_err());
    let before = session.json().unwrap();
    assert!(session.apply(Edit::DuplicateTool { id: 77 }).is_err());
    assert!(session.apply(Edit::RemoveTool { id: cutter }).is_err());
    assert_eq!(before, session.json().unwrap());
    session.apply(Edit::RemoveTool { id: 77 }).unwrap();
    session.project().tool_library.validate().unwrap();
    session.apply(Edit::Undo).unwrap();
    assert_eq!(before, session.json().unwrap());

    let mut full = ToolLibrary::milling_examples();
    full.tools.resize(1000, full.tools[0].clone());
    for (i, t) in full.tools.iter_mut().enumerate() {
        t.id = 1 + i as u64;
        t.post.number = 1 + i as u32;
    }
    let mut session = Session::new(Project {
        tool_library: full,
        ..Project::default()
    });
    assert!(session
        .apply(Edit::AddLibraryTool {
            tool_kind: ToolKind::Holder
        })
        .unwrap_err()
        .contains("1,000"));
    assert_eq!(session.project().tool_library.tools.len(), 1000);
}

#[test]
fn merging_a_library_preserves_a_legacy_parts_setup_cutter() {
    let mut session = Session::new(Project::default());
    session.apply(Edit::ImportPart { part: part() }).unwrap();
    assert!(session.project().tool_library.tools.is_empty());
    let original = session.project().tool.clone();
    session
        .apply(Edit::ImportLibrary {
            data: include_str!("../examples/tools.cam-tools.json").into(),
            replace: false,
        })
        .unwrap();
    let cutter = session.project().library_tool(None).unwrap().unwrap();
    assert_eq!(cutter.dimension("diameter"), original.diameter);
    assert_eq!(cutter.name, original.name);
    session.project().tool_library.validate().unwrap();
    session.apply(Edit::Undo).unwrap();
    assert!(session.project().tool_library.tools.is_empty());
}

#[test]
fn replacing_a_tool_rebinds_inherited_and_explicit_references_in_one_edit() {
    use opensourcecam::tool_library::LibraryTool;
    let mut p = Project::default();
    p.ensure_tool_library();
    let id = p.active_tool.unwrap();
    p.operations[0].tool_id = None;
    p.operations[0].preset_id = None;
    p.operations[1].enabled = false;
    let mut replacement = LibraryTool::new(23, 23, ToolKind::FlatEndMill);
    replacement.default_preset = 9;
    replacement.presets[0].id = 9;
    p.tool_library.tools.push(replacement);
    let mut unfinished = LibraryTool::new(24, 24, ToolKind::Holder);
    unfinished.geometry.insert("bore_diameter".into(), 2.);
    p.tool_library.tools.push(unfinished);
    let mut session = Session::new(p.clone());
    for replacement in [id, 24, 500] {
        assert!(session
            .apply(Edit::ReplaceAndRemoveTool { id, replacement })
            .is_err());
        assert_eq!(session.project(), &p);
    }
    session
        .apply(Edit::ReplaceAndRemoveTool {
            id,
            replacement: 23,
        })
        .unwrap();
    let after = session.project().clone();
    assert_eq!(after.active_tool, Some(23));
    assert_eq!(after.active_preset, Some(9));
    assert_eq!(after.operations[0].tool_id, None);
    assert_eq!(after.operations[0].preset_id, None);
    assert_eq!(after.operations[1].tool_id, Some(23));
    assert_eq!(after.operations[1].preset_id, Some(9));
    assert!(after.tool_library.get(id).is_err());
    assert!(after.tool_library.validate().is_err());
    session.apply(Edit::Undo).unwrap();
    assert_eq!(session.project(), &p);
    session.apply(Edit::Redo).unwrap();
    assert_eq!(session.project(), &after);
}

#[test]
fn holder_replacement_checks_every_shank_before_committing() {
    use opensourcecam::tool_library::LibraryTool;
    let mut p = Project::default();
    p.ensure_tool_library();
    let mut second = LibraryTool::new(2, 2, ToolKind::FlatEndMill);
    second.geometry.insert("shaft_diameter".into(), 8.);
    p.tool_library.tools.push(second);
    for t in &mut p.tool_library.tools {
        t.holder = Some(3);
    }
    for id in 3..=5 {
        let mut holder = LibraryTool::new(id, id as u32, ToolKind::Holder);
        holder
            .geometry
            .insert("bore_diameter".into(), if id == 4 { 6. } else { 10. });
        p.tool_library.tools.push(holder);
    }
    let mut session = Session::new(p.clone());
    assert!(session
        .apply(Edit::ReplaceAndRemoveTool {
            id: 3,
            replacement: 4
        })
        .unwrap_err()
        .contains("clamping range"));
    assert_eq!(session.project(), &p);
    session
        .apply(Edit::ReplaceAndRemoveTool {
            id: 3,
            replacement: 5,
        })
        .unwrap();
    for t in &session.project().tool_library.tools[..2] {
        assert_eq!(t.holder, Some(5));
    }
    assert_eq!(session.project().operations, p.operations);
    session.apply(Edit::Undo).unwrap();
    assert_eq!(session.project(), &p);
}

#[test]
fn incompatible_preset_on_disabled_operation_preserves_assignments_and_history() {
    let mut p = Project::default();
    p.ensure_tool_library();
    let id = p.active_tool.unwrap();
    p.operations[1].enabled = false;
    let mut replacement = p.tool_library.get(id).unwrap().clone();
    replacement.id = 42;
    replacement.post.number = 42;
    replacement.presets[0].strategies = vec![p.operations[0].strategy];
    p.tool_library.tools.push(replacement);
    let mut session = Session::new(p.clone());
    let error = session
        .apply(Edit::ReplaceAndRemoveTool {
            id,
            replacement: 42,
        })
        .unwrap_err();
    assert!(error.contains(&p.operations[1].name), "{error}");
    assert_eq!(session.project(), &p);
    assert!(!session.view().can_undo);
}
