# Current architecture

OpenSourceCAM is one Rust package. Modules provide boundaries; there is no enforced
multi-crate layer graph yet. The browser uses a Rust editing session; the native desktop history remains separate.

| Layer | Files | Responsibility |
| --- | --- | --- |
| Domain | model, operation, machine, machine_library, tool_library, process, workspace | Shared project data and validation |
| Geometry and computation | blank, workholding, import, features, collision, machining, surface, stock, cam | Bounded import, planning and sampled simulation |
| Output | post, files | Controller formats, preflight and native atomic file writes |
| Application calculations | commands | Generate, export, simulate, stock/surface planning; errors returned without dialogs |
| Editing session | session | Atomic draft replacement, operation management, bounded undo/redo |
| Native adapter | main, ui, mesh_view | CLI, desktop editing and graphics |
| Browser adapter | web.rs, web/worker.js | WASM transport to shared application commands |
| Browser presentation | web/app.js, shell.js, viewport.js, index.html, style.css | Touch-oriented controls, workspace persistence, file downloads |

Both `--command` in the CLI and the browser dispatch through `commands::execute`.
Command ids are generate, export, simulate, recognize, plan and surface. For example:

```sh
cargo run --locked --no-default-features -- --command generate examples/tray.cam.json
```

The output is JSON; export returns a JSON string containing G-code. Existing CLI
commands retain their original formats. Calculation commands do not mutate input
projects; planning returns a new project. Native desktop actions still call the
same underlying Rust functions directly. Browser edits and undo/redo now run through session::Session. Native desktop
history and edit grouping have not yet migrated. The session API is available
in native builds for that subsequent integration.

The browser keeps the Rust engine in a worker. File dialogs/downloads and local
storage remain platform responsibilities. Native STEP/IGES needs the bundled
Python/OCP runtime. Browser CAD runs in a disposable OpenCascade WASM worker;
its output passes Rust Part/Project validation. STL/OBJ use shared Rust parsers.

## Quality and deployment

After installing the prerequisites documented in PWA.md / NATIVE_GUIDE.md:

- `python3 scripts/check.py native`: formatting, desktop Clippy/tests, headless tests.
- `python3 scripts/check.py web`: formatting, web-feature Clippy/tests, WASM build,
  packaging, smoke tests of the packaged site, update/recovery browser tests.
- `python3 scripts/check.py all`: both gates, stopping on failed commands.

Browser tests require `npm ci` in web and Playwright Chromium (set CHROMIUM_PATH
when it is not /usr/bin/chromium). The hosted Ubuntu web job selects its installed
Chrome/Chromium and records the version, avoiding per-run apt/font and browser
downloads; missing browsers still fail the job, and the complete browser gate runs.
Windows native checks need Python available as
python3. The web build script uses Bash. Neither gate installs OS/browser packages.
Routine CI focuses on the browser gate plus headless Rust formatting, Clippy and
tests with `--no-default-features`. Native desktop development and automatic
release packaging are paused. The optional native job only runs on manual
workflow dispatch with `build_native` enabled; it retains release and bundled CAD
checks. Routine core/browser success does not imply native package validation.

Successful main web builds update gh-pages and explicitly request a Pages build.
GitHub must be configured to serve gh-pages / root. Local tests do not establish
that the remote CI passed or the website finished publishing.

## Draft editing

Session edits construct a candidate before replacing the current project. Failed
commands leave project and history unchanged. New successful edits invalidate redo.
History is bounded to 30 entries / 8 MiB of retained metadata/geometry estimates and resets on reload.
Large snapshots can exhaust the history budget; autosave and downloaded backups
remain separate protections. A typed draft may temporarily contain invalid machining
values so it can be repaired; generation/export still use the full existing validation.
The browser keeps only a presentation copy of the committed session view. Its worker
owns the session and calculates against that state; JavaScript has no undo stack.

Setup actions (stock fitting, CNC profile application, tool-library import and
reference-model insertion) and candidate-feature operation creation are Session
transactions. Recognition and feature-to-operation conversion use shared Rust
functions. The browser renders reference meshes from Rust-transformed vertices;
no independent fixture coordinate calculation is used in JavaScript.

## Large-model memory and rendering

STL import interns exactly equal vertex coordinates; it retains every nondegenerate triangle and
its winding, with no geometric decimation. Zero-area import cleanup is reported below. Import commits directly inside the
worker's Rust session rather than sending a project to the page and back again.
Calculation commands borrow the session project instead of serializing/reparsing it.
Undo snapshots clone Project metadata and share immutable Geometry through Arc;
unchanged geometry from browser metadata replacements is reattached to the same Arc.
The history budget excludes geometry shared with the current project, and includes
unique older meshes retained by undo. Browser views serialize borrowed project data
without an intermediate serde_json::Value representation of the whole mesh.

Device-local project snapshots live in `web/storage.js`: IndexedDB stores the current
and previous serialized projects in one transaction, with ordered asynchronous
writes. Startup migrates legacy localStorage saves only after a successful commit;
corrupt JSON remains available for raw recovery. Preferences and the existing local
component libraries retain their own storage. The footer marks a project saved only
after transaction completion, and service-worker updates await the pending save.

The page caches compact project JSON per committed revision; the advanced editor
is populated lazily for large projects. Canvas redraws are coalesced, geometry
paths cached/batched, backing buffers bounded to 4 million pixels and DPR 2, and
main workpiece solids rendered at full resolution in WebGL. Wireframe previews
may sample large meshes; software solid rendering retains every triangle. Reference
model previews preserve every face and shared vertex within the existing
16-model / 300,000-reference-triangle workspace limits. Software fallback also
retains complete fixture and workpiece surfaces; stock simulation retains its grid
approximation. The camera fits the complete stock/part volume,
including negative Z; orbit, zoom and pan are display state only.
This limit is presentation-only and is disclosed in the preview; full geometry
remains available to validation, planning, simulation and project downloads.

## Restored browser workflow

Process and tool editor catalogs come from Rust definitions, including all nine
processes and 37 library kinds. Shared Session transactions create process-specific
projects, retain process identity when importing a part, add typed strategies and
manage library tools/presets. Planned motion engines remain disabled. Planner
options deserialize into machining::PlanOptions; commands::plan_project dispatches
to the native planners. Browser planning commits inside the worker and returns
notes with the new Session view, avoiding a large project round trip.

Illustrative tool/holder geometry was extracted from the native library renderer
into tool_preview::assembly. Both UIs consume that helper; it is not collision
geometry. Browser stock simulation renders the actual mesh from stock::simulate,
with a display toggle and sampling/detail control. Operation path indices support
selected-operation filtering without changing generated/postprocessed paths.

## Browser cancellation and graphics recovery

A long browser job first obtains a Session history checkpoint. Its current meshes
are references to the already-cached committed project, not additional serialized
copies. Unique older geometry is stored once; project metadata references that pool.
Cancellation terminates the worker, restores the committed project and both history
stacks in a new worker, checks base-geometry fingerprints, and resumes editing.
Restoration returns history flags rather than another large presentation copy.
Checkpoint parsing remains size-bounded and rejects invalid geometry references.

The viewport handles WebGL context loss and rebuilds its GPU resources on restore.
Software rendering remains available when WebGL is unavailable. Camera movement,
selected-path filtering, inspector resizing and playback do not create project edits.
Model-link fingerprints canonicalize signed zero, matching browser JSON number
semantics. Older links containing negative-zero hashes may need rebuilding; export
validation is retained.

Explicit operation replacement validates a planning input with the discarded old
operations removed. This lets stock fitting or model-placement changes be repaired
by rebuilding, while generation/export continue to reject stale geometry links.
The resulting new operations still pass the shared planner/path validation.

Browser field edits update the presentation draft and are committed together after
focus leaves the fields. Every action flushes that draft first. This prevents a
field's blur handler from disabling and swallowing the button tap that follows it.
During the commit, the matching presentation object is retained so queued control
closures keep valid references; history flags come from Rust, and the GPU scene is
invalidated after geometry/setup changes. Invalid commits roll back atomically.

## Manufacturing shell and physical blanks

The browser shell owns command presentation, modal drafts and software preferences.
Its operation Save and setup actions are Rust Session transactions. MachineRecord
normalization and portable import validation also run in Rust. Custom machine records
and explicit tool device libraries use browser storage; project state retains its
applied machine/post and tool definitions. Cancellation checkpoints retain part
rotation and configurable vise metadata.

Project format 10 introduced part rotation and StockProfile. Existing axis-aligned stock
fields retain the work-axis envelope. StockDefinition records physical block sizes
or cylinder diameter/length plus XYZ orientation. Rust supplies world matrices and
blank outlines to the viewport. Planning containment and stock simulation use the
physical solid; the JavaScript renderer only applies supplied display matrices.
FitStock preserves the selected profile. PlanOptions.fit_stock defaults true for
legacy callers; the browser explicitly sends false when using its measured Setup.
Zero part rotation preserves prior geometry-link hashes.

The example vise is original generated geometry, stored as a workspace reference
with its ViseSpec. Imported references keep their existing placement controls.
Native display and shared calculations understand these project fields; the new
modal/ribbon workflow and stock definition editor are browser features.

## Stock playback and drilling

Project format 11 adds standard single-feed drilling and optional peck re-entry
clearance. Older `drill` operations retain their peck identity; legacy project
migrations preserve existing geometry-link identifiers. All cycle motion and
cutter compensation remain in Rust. Circular outside corners use a circumscribed
tangent polygon bounded by chord tolerance, avoiding the gouge of inscribed chords.

Generated path presentation includes Rust-computed start/end seconds for each
move. Both the cursor and stock snapshots select the same estimated-time prefix.
WebSession caches one preflighted PlaybackPreview path, invalidating it on every
successful edit/import/plan. A generate response includes its bounded uncut stock
mesh. The browser requests stock updates paced by animation frames (64 cells by default), with
one request in flight and only the latest target queued. Rust retains the sampled
heightfield and advances only newly elapsed motion. Tight swept-capsule row bounds
avoid scanning diagonal bounding rectangles; already cleared cells skip cutter
contact evaluation. Changed eight-row mesh strips travel as transferable Float32
buffers. The renderer replaces those strips and retains other GPU buffers. Epoch
and revision checks reset/discard stale state after seeking or editing. These updates share stock
removal, omitting repeated target recognition/collision reports;
path preflight and full inspection keep those checks. Browser code does not perform
stock removal. The detailed inspection/export route remains independently checked.

Application confirmations use themed HTML dialogs with cancel/Escape and focus
restoration. The browser's own unsaved-page departure protection remains controlled
by the browser. Tool-preview dimension anchors and values come from Rust in the
assembly coordinate frame; SVG overlays project those points using the display
camera. Focusing a dimension selects a front view, and the drawing stays visible
while editing on small screens.

Playback resolves the effective operation tool in Rust and reuses the library's
tip-at-zero assembly meshes, including the configured shaft and holder. The page
keeps at most four assemblies, requests one at a time and preloads the next
distinct tool. Only the current tool occupies GPU buffers; stock updates do not
rebuild those buffers. A display translation places its tip at the shared cursor,
with depth-tested solids in WebGL and depth-sorted faces in software fallback.
The camera freezes its scale and pivot until an explicit Fit command. Playback and tool changes never refit the view. Fit all can include the current path/tool envelope; orbit pivots on the visible surface beneath the pointer. Legacy jobs use their setup dimensions and are labeled as legacy tools.
Display geometry does not alter collision envelopes, removal or posted tool offsets.

## Geometry targets and offset clearing

Project format 12 records the selected setup face and operation-specific machining
face/opening depth. Legacy projects migrate with the highest XY plane and zero
opening depth. Geometry-link hashes include explicit face/opening selections while
preserving older hashes when these fields are absent. Checkpoints retain the setup
face through undo/redo and cancellation.

`faces` groups connected coplanar triangles and resolves camera-ray selection in
Rust. `commands::geometry_query` supplies face lists, selected outlines and linked
operation drafts. Selecting a side face is an explicit Session transaction that
aligns its normal to +Z and fits a new blank. Recognition uses the selected level;
features obstructed above it are rejected. Opening depth is geometric metadata;
only a preceding whole-stock facing pass proves that higher stock can be skipped. Native recognition also respects a
stored setup plane. Browser recognition is a responsive nonmodal dock so the list
and actual highlighted workpiece can be inspected together.

`roughing` constructs conservative free regions from triangle-hierarchy cutter contact and
clears offset contours at successive tool step-downs. Eroded grid shells bound
spacing in both axes; routing links only traverse protected free-cell edges.
Connected regions stay at Z; separate components retract. Surface finishing is a separate operation. Facing is limited to the highest target surface.

Detailed stock inspection and explicitly selected live previews support up to 512
cells per side. High-detail generated meshes have a separate bounded triangle
budget; input mesh limits remain unchanged. Browser preferences select 50, 100 or
200 million expensive removal evaluations per update/inspection. Auto selects
100 million when the browser reports at least 4 GiB device memory and four logical
processors, otherwise 50 million. This is a capacity hint, not a free-memory probe.
A separate traversal cap is four times the selected evaluation budget. Native
default calculations retain 50 million. See
[MACHINING_WORKFLOW.md](MACHINING_WORKFLOW.md) for scope and limits.

Surface contact now uses `contact.rs`: a triangle bounding hierarchy, analytic capsule/triangle contact for flat cutters, clipped local patches, conservative ball-cutter contact bounds and cancellable subdivision. `surface.rs` makes adaptive finishing spans; `roughing.rs` retains its separate bounded clearing grid. Browser Setup surveys use `GeometryQuery::Survey`, while contextual plane recognition remains available to legacy planning/native callers. Geometry-only feature drafts resolve selections against Rust recognition and defer cutter-fit validation until tooling can be edited.

Detailed feature surveys augment conservative prismatic planning with connected wall-profile chains and recessed floor regions. `Feature.detail.triangles` refers to the original mesh ordering for exact surface highlighting; profile/island metadata supports inspection without enabling unsupported simple machining. Browser markers and the part tree share a single selection and pending operation draft.

`post::checked_geometry_path` is the shared planning/simulation preflight; `checked_path` adds export post/tool-change validation. Manual-change approach/return routes receive travel and fixture checks in addition to the cutting path. Export emits calibrated compensation and controller-specific operator stops; controller-managed M6 motion remains the controller's responsibility.

Browser stock simulation requires current generated, nonempty toolpaths. Editing
invalidates them and disables stock simulation until generation succeeds. Inspection
and playback share one resolution control; updates have no fixed timer/FPS cap,
with one worker request in flight and only the latest target queued.

New STL/OBJ model imports and CAD tessellations automatically discard zero-area
triangles and orphan vertices, preserving valid face coordinates and winding without a welding
tolerance. Removed counts are retained in geometry metadata and shown in the
browser import status and Setup. Input limits, coordinate/index checks and strict
project validation remain. All-degenerate meshes fail without replacing the
workspace. Cleanup does not fill holes or certify manifold/closed geometry;
existing saved projects are not automatically rewritten because face links may exist.

Imported-vise profiles use two picked gripping faces, a measured closing-travel
limit and a movable rigid group. Browser STEP/IGES imports retain each source
solid/shell mesh as a named component, including its assembly path when supplied
by the kernel. Vertex sharing and planar-face grouping stay within those component
boundaries, so touching parts are not fused. The setup lists the components and
highlights each one; the movable gripping component is mandatory and additional
inserts/fasteners can be attached to its rigid group. Other components keep their
imported relative positions. The group has one work X/Y translation with a travel
limit; imported CAD mates and general assembly constraint solving are not supported.
STL/OBJ, older saved imports and the paused native CAD adapter have no source
component identities and retain the exact-connectivity fallback; touching mesh
shells may be indistinguishable. Reimport a browser STEP assembly to obtain its
component metadata. The supported contact remains unrotated rectangular stock,
opposing rectangular planes, and straight jaws with their moving geometry behind
the gripping plane. Fused solids, stepped/curved contacts and other orientations
still require prepared geometry.
Clamp places the vise around the stock at the specified jaw grip and materializes
the closed jaw mesh. SAT stock/fixture surface interference and closed-shell stock
containment are checked atomically. The same posed mesh feeds existing tool/shaft/
holder clearance preflight; edits invalidate paths. Jaw interpolation is display
only. Internal vise self-clearance, supports/parallels and physical clamping forces
are not simulated. Work coordinates are used; existing machine/work-origin frames
remain available for static placement and future machine visualization.
Profiles persist through project saves, undo and worker recovery. Device-local IndexedDB
vise library records and portable JSON profiles reuse the prepared model and
configuration. Library export restores the jaw's open geometry; no machine
connection or calibrated controller binding is created.

Model imports accept at most 250,000 triangles / 750,000 imported vertices. CAD
tessellation shares exactly equal vertex coordinates within each source component;
it does not weld nearby points, discard faces, or relax the existing 0.1 mm
linear / 0.3 rad angular tessellation settings. The 32 MiB source file limit,
16-model / 300,000-total-reference-triangle workspace budget and simulation mesh
budgets remain separate and unchanged. Large supported inputs still need device
verification; exceeding the new cap fails before changing the workspace.

Reference assemblies now have an expandable component list below Workholding in
the Project & operations browser. Clicking a component recolours its existing
render buffer instead of drawing a coplanar duplicate. Clamping controls are
non-modal; moving-group checkboxes live in the component tree. Selection and
reference framing retain the complete source geometry. Import and scene selection
frame the reference itself rather than including a distant stock origin. The
viewport includes a scene-sized grid and a camera-oriented XYZ indicator.

Shared Session placement transactions support reference XYZ offsets, XYZ rotation,
work/machine frames and XY centering over stock. Individual CAD components can
be positioned by their center in work millimetres and rotated by explicit XYZ
increments about that center. These edits bake into the geometry consumed by
clearance checks and survive undo/save/recovery; moving a component clears its
clamping profile, and closed jaws must be opened before repositioning. Changing
assembly orientation/frame also clears the profile. This is positioning and rigid
jaw grouping, not a general CAD mate solver or internal vise mechanism simulation.
Clamping remains limited to the documented parallel-jaw geometry and stock cases.
The clamp panel and travel errors report opening, stock span, required closure and
the configured travel allowance; face queries inspect only the selected source
component instead of grouping all triangles in a detailed vise repeatedly.

Clamp stock applies the current clamping draft and closes in one atomic Session
action, without requiring a separate Save click. Missing selections and rejected
travel produce visible errors; an already fitting blank reports zero jaw travel.
Scene centering ignores unused source vertices, matching the rendered mesh.

## Three.js viewer and performance

The WebGL path now uses packaged Three.js BufferGeometry, an orthographic camera,
per-component scene objects and cached indexed meshes. The pinned r162 dependency
preserves WebGL 1 support as well as WebGL 2; its MIT license is included under
`vendor/three-LICENSE.txt`. Both the module and license are cached offline. The
software fallback, touch gestures, face selection, tool dimension preview, stock
playback, fixture selection, clipping-free reference framing and graphics recovery
remain covered by browser tests. Scene projection is exposed through the viewport
projection method rather than tests depending on custom shader uniforms.

Raw geometry keys and transforms come from Rust. Rigid positioning updates object
matrices, while exact-shape caching can share repeated component buffers. GPU
positions are relative to a local mesh origin for precision at distant placements.
Cache lookups verify geometry data before deduplicating hash buckets; cached unused
meshes have a 64 MiB budget and geometry/material resources are disposed explicitly.
Display normals remain flat across triangle boundaries without duplicating every
vertex; devices lacking the relevant WebGL extensions use expanded geometry.
No CAM geometry, tolerance, import limit or export check is reduced for rendering.

The Rust browser adapter caches current reference previews and geometry keys by
shared Geometry ownership plus placement, and caches the active part fingerprint.
Caches retain current models only, and machine-frame previews invalidate when the
work origin changes. Face picking transforms shared vertices once per query.
Stock playback reuses Rust-provided interleaved position/normal arrays, updates
only dirty strips and retains model/tool buffers; line geometry drops unused normal
fields on the WebGL path. The axis widget and drawing surface resize only when
the relevant view state changes. These are scoped optimizations, not a claim that
every CAM algorithm has been replaced or that arbitrary assemblies are certified.

2D offset clearing uses the shared bounded offset-contour engine with a planar
free-cell mask. Cutter-radius plus cell-diagonal dilation protects complete cells
and their linking edges. Above-cut model triangles are clipped and projected at
each depth, so upper layers clear over lower features. Linked face holes are not
fixed islands: model geometry supplies obstacles at the current cut height.
Manual exclusion rings remain protected. Contours in a connected free region link
at cutting depth; disconnected regions retract. Overlapping blocked scanline
intervals merge before mask construction. This is offset clearing, without a
constant-engagement guarantee. The grid is bounded to 262,144 cells and can leave
conservative residual stock controlled by Toolpath resolution.


Planar clearing separates its reference face from its machining boundary.
`clearing_boundary` is optional for saved-file compatibility: linked operations
use the stock boundary by default, and numeric regions use the selected boundary.
Stock mode extends the planar mask into air so complete stock-edge coverage does
not depend on eroding a selected face. Model projections still protect raised
geometry at every depth. Spindle-relative traversal and its displayed mode share
`operation::clockwise_for` rather than independent UI/generator formulas.
Outside clearing with a picked floor uses the linked face for bottom Z and
projects material at each stepdown. Boundary-chain selections additionally
retain the selected contour at every level.
Pocket entry resolves angle/feed from the measured preset with conservative caps;
Circular wall passes share a parametric tangent-lead helper. Exposed-surface
confirmations and pre-roughed contour choices are manufacturing state, not camera
or presentation state. See TOOLPATH_AUDIT.md for method contracts and references.

## Remaining stock and analytical motion

`material::RemainingStock` is the bounded whole-cell upper-height certificate used
by sequence preparation, local clearance and rest-chain omission. It shares cutter
profiles and swept-capsule bounds with `stock::Grid`; sampled preview heights are
never used as clearance proof. Local fixture heights use a cached triangle tree,
with full swept collision preflight retained for export. `cam::ArcSpan` records
analytical circular/helical motion alongside its bounded linear samples. Posts
validate true-curve extrema/feed and fixture envelopes before emitting G2/G3 with
G91.1 I/J centres; unsupported/uncertain spans retain G1. Browser mode/resolution/epoch
keys invalidate incremental simulation together. See
[remaining stock and arcs](REMAINING_STOCK_AND_ARCS.md) for controls and limits.

Path presentation groups line buffers by operation and motion class. Each group
keeps a sparse sorted list of global move-end indices, so playback clips each
buffer with binary search and total index storage remains proportional to moves.
Hover changes material colors only. Timeline sections consume existing Rust timing;
JavaScript does not estimate machining time or alter stock-removal scope.

New browser milling workspaces include editable example tools for common cutter and
holemaking types. Existing libraries can add these through an undoable Session edit,
which uses ordinary library remapping and preserves assigned tools. Legacy library
migration remains separate and retains its original single-tool bridge.

A selected open pocket floor retains the Pocket strategy and its selected boundary.
Its model-aware planar offset paths protect geometry above each cut level; this
region mode currently uses plunge entry. Numeric rectangular pockets support
plunge, ramp and helix entries. Conservative remaining-stock proofs can remove air
spans and shorten links only when the complete tool and fixture route is clear.
Flat-endmill simulation preserves vertical shoulders with merged terrace strips;
curved-only jobs retain the upper-height surface approximation. Both remain 2.5D.

## Three-axis finishing

PlanOptions.surface_finish defaults to parallel_finish. The other accepted IDs
are cross_finish, radial_finish and waterline_finish. Optional surface_angle
is a pass setting in degrees for the three scanning patterns. Legacy model
link identifiers are unchanged. Each new strategy has its own fingerprint tag.

The Scan frame in contact.rs projects hierarchy bounds and reached triangles
into the pass frame. The same contact solver checks arbitrary parallel rows,
two orthogonal families or diameters without rebuilding the tree per direction.
surface.rs schedules waterline levels and exterior.rs unions the offset cutter
bands at each level. cam.rs emits checked approaches, ramp entries and cuts.
The same motion stream drives playback, removal, inspection and NC export.
