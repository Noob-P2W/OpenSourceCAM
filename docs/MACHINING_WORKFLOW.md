# Machining geometry and clearing

The illustrated references guided the offset-style roughing, face-to-model
semantics and operation help. The icons are original diagrams. Only implemented
strategies are offered; adaptive engagement control, blend, scallop, steep/shallow
and automatic deburring are not introduced by this change.

## Plane, feature, operation

In **2.5D milling → Recognize**, list model faces or use **Select face** in the
viewport. Selecting an upward horizontal face sets the XY machining level.
**Recognize features** searches openings at this level. The list stays open while
selecting a candidate highlights its outline on the model. Then create a matching
operation from the ribbon, or add its disabled review operation from the list.
The operation's Geometry tab also offers recognized targets.

A side or tilted face needs **Align face to +Z & fit stock**. This creates a new
three-axis setup orientation, fits a blank with top/backing allowances, and records
the selected face. Review fixture placement after this change. Existing linked
operations become stale and cannot export until rebuilt. This is setup rotation,
not simultaneous multi-axis machining or G18/G19 milling.

Recognized geometry retains its opening and bottom Z. Depth passes account for raw stock above the opening. An earlier enabled
whole-stock facing operation can establish a cleared top level and skip those
passes; an opening in the target model alone does not prove that stock is air. Features obstructed by higher model surfaces
are rejected. Recognition remains conservative: vertical circular holes and
rectangular blind pockets without islands/tapers; general surfaces use 3D planning.
Large faceted models show the 500 largest planar faces in the list; picking can
select other planar facets directly.

Facing removes blank material only down to the highest target surface. The default
depth comes from the model. A selected recessed face cannot authorize whole-stock
facing through higher geometry. If the model already touches stock top, add a top
allowance under **Setup → Stock → Top allowance**, then **Fit stock to part**, before facing. Backing allowance is set alongside it. Manual work without an imported target retains its
explicit facing depth.

## Grouped 2D operations

Pocket groups rectangular and circular clearing, with optional bounded ramp/helix
entries. Contour accepts planar model/numeric chains; Slot, Trace, hole-wall
milling and V-cutter finishing share the operation editor. Read [2D milling](MILLING2D.md)
for implemented behavior and limits, especially precleared bore/boss stock,
thread cutter requirements and the distinction between smooth trochoidal
roughing and constant-engagement adaptive clearing.

## 3D offset roughing

Roughing descends at the tool/preset step-down and clears constant-Z offset contours
at each layer. A conservatively dilated target heightfield protects the complete
cutter footprint and every cell edge. Offset spacing bounds diagonal as well as
straight-pass separation. Rings wrap around protected islands. Connected contours
use checked links at cutting depth; disconnected regions retract to clearance.
The finishing cycle runs as a separate operation.

These are conventional offset paths. Entries and links can cut full-width slots;
there is no constant-engagement or adaptive-feed guarantee. Ball-tool roughing uses
a conservative cylindrical footprint; subsequent finishing removes that remaining
stock. Grid step and allowances determine retained material and faceting. The
existing 262,144-cell surface grid, 50-million-work and 200,000-move limits remain.

## 3D surface finishing

Import a closed workpiece, check Setup and select a center-cutting flat or ball
end mill. **3D milling → Rough + finish…** pairs 3D offset clearing with one of
the following cycles. Each is also available on the ribbon for an existing job.
Use **Passes** to adjust the pattern and stock allowance. Regenerate and inspect
the paths after every change.

| Cycle | Useful for | Controls |
| --- | --- | --- |
| Parallel finishing | Shallow slopes and elongated features | Pass angle and stepover |
| Crosshatch finishing | Curvature in two directions | First angle and stepover. The second sweep is perpendicular |
| Radial finishing | Domes and round bosses | Starting angle and outer spacing. Diameters pass through the center of the model's XY bounding box |
| Waterline finishing | Steep sides, islands and accessible internal walls | Maximum vertical layer spacing, milling direction and ramp limits |

Angles run counterclockwise from work X, from −360° to 360°. Forward and reverse
refer to the pass direction in that rotated frame. Alternate reverses successive
rows. Radial passes cover half a revolution because every pass spans a diameter.
The angular increment bounds arc spacing at the projected outer reach, so passes
are denser near the center. The three scanning cycles default to a 12.5% stepover
and cap it at 50% of cutter diameter. **Heights & accuracy** controls local
surface sampling and contact tolerance. Both ends of a linear span clear the
computed swept envelope. Conservative spans may bridge small depressions.
Stepover and sampling determine residual stock together with the mesh and tool.

Waterline starts below the highest model point and divides the depth into equal
levels down to the operation floor, adjusted for axial stock and rounding.
Maximum layer spacing defaults to 0.2 mm and is capped by the tool step down.
At each level, projected material above the tip is offset for the cutter and
radial stock. A ball mill uses nested cylindrical bounds with 8 to 512 radial
bands. Decreasing layer spacing also refines the ball approximation. Offsets
include a 0.012 mm radial reserve for clipping and rounding. Each loop has a
separate entry. If a direct entry cannot be verified, the tool ramps down from
stock top along the loop before making a full level pass. Very short loops can
exceed the ramp limit. Add a scanning cycle to finish shallow areas and flats.

The earlier enabled 3D clearing operation must reach the finish depth. The
planner checks its axial and radial allowances against the finish tool's step
down and radius. This check alone does not establish uniform engagement,
especially when changing cutters. Review residual stock, overrun beyond the
blank, clamps, tool reach and NC output. All cycles use a fixed +Z tool axis and
the entire linked model. Undercuts and hidden regions need another setup.
The engine rejects excessive work, including over 100,000 finishing spans per
operation or over 2,000 waterline levels. Split the job or increase spacing if
needed. The sampled stock display cannot certify a gouge-free result.

## Tools and simulation

**New tool** opens a type chooser and appends a separate, uniquely numbered record.
It does not open or edit the previous tool. Existing operation defaults remain
assigned when adding tools to an existing job. The table combines text search
with an exact cutting-tool type filter. New empty jobs can still activate their
newly created tool.

Detailed inspection offers up to **512 cells** on the stock's longest side. Inspection and playback share the **Stock simulation resolution** selector;
Standard/64 is the default. Live
updates retain previously removed stock and replace only changed mesh strips,
with animation-frame pacing and one calculation in flight. Seeking and
rewinding reset stale incremental state at every resolution. The detailed simulation is
bounded to 512² cells and 2 million generated
triangles above 192 cells. Lower detail retains the previous 100,000-triangle cap.
**Settings → Simulation calculation budget** selects Auto, Standard (50 million),
Extended (100 million) or High (200 million) expensive removal evaluations per
update or inspection. Auto chooses 100 million if the browser reports at least
4 GiB memory and four logical processors; browsers without those hints use
50 million. This does not measure current free memory. A separate bounded traversal
guard also remains. The choice also applies to remaining-stock OBJ export.
These are display budgets; import and machining validation are unchanged.
High settings can take longer and need more memory; cancellation remains available
for detailed inspection.

Browser stock simulation requires current generated, nonempty toolpaths. Editing
invalidates them and disables stock simulation until generation succeeds. Inspection
and playback share one resolution control; updates have no fixed timer/FPS cap,
with one worker request in flight and only the latest target queued.
