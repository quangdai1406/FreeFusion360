# Changelog

All notable changes to `calibr` are documented in this file.

Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).
`calibr` uses [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed

- A `hole`, or a linear, circular or mirror pattern that cuts (cut source features, or `subtract` into another body), is now refused on a body made with `coil` or `pipe`, or one that took one in by union, intersection, group, knit, copy or pattern merge. Old files with such features now give this error instead of a body. This includes holes in the flat ends of a pipe. Extrude, revolve and boolean cuts are not refused and can still give a wrong body with no warning.
- CAM posting in the app now runs the safety gates (lint, gouge, collision, flute length, rapids into stock) before any G-code is shown; a failed gate gives an error and no G-code. Uncut material is not refused: the G-code header and the status carry a warning. Rapids below the stock top that keep the whole tool over the stock and hit no stock are posted with a note; vises and clamps are not checked. A gate that could not run is marked `NOT CHECKED`. Indexed (3+2) output and Python `post` output now carry a `NOT CHECKED` header line.

### Added

- `calibr finish waterline`: constant-Z wall finishing of one closed convex boss with a ball end mill from a tool library. Every value is required (`--tools`, `--tool-id`, `--stepdown`, `--chord-tol`, `--tolerance` up to 0.05 mm, `--bottom-z`, `--stock-top-z`, `--safe-z`, `--dialect`). It runs the same safety gates and flute length rule as `calibr finish raster`, and a failed gate writes no file. Any other shape is refused, also a boss on a wider base plate. Flat tops are not finished, and the wall is not fully finished up to one tool radius above `--bottom-z`; the program header says so. Each level starts with a plunge at the plunge feed, so the stock must be roughed first. The gouge check samples cells of 0.5 to 2.5 mm against the part mesh, which can lie inside a curved surface by about 0.002 mm on cylinders and cones and about 0.004 mm on doubly curved faces such as a fillet on a round edge. A very thin part can be refused because no cell lands on its top. Parts with many triangles take a long time.
- `calibr finish raster`: X raster finishing of roughed stock with a ball or flat end mill from a tool library. Every value is required (`--tools`, `--tool-id`, `--stepover`, `--step`, `--tolerance` up to 0.05 mm, `--bottom-z`, `--stock-top-z`, `--safe-z`, `--dialect`). The safety gates run first and a failed gate writes no file. Uncut material does not stop the write: the program header and the output carry a warning or `NOT CHECKED`. The gates take the stock as a solid block up to `--stock-top-z`, so a program that takes the tool tip more than the flute length (or stickout) below that top is refused; the gouge check samples cells of 0.5 to 2.5 mm against the part mesh. Vise, clamps and table are not checked.
- `python/calibr/thickness_compare.py`: compares the average thickness estimate from `calibr forming thickness` with measured points (`python python/calibr/thickness_compare.py measured.csv parts.csv [--out diff.csv]`; `--help` lists the CSV columns). It writes measured minus estimate at each point and the largest difference, sets no pass limit and stops on a missing or bad value. The estimate is one average for the whole part, so it is not a check of local thickness.
- Motion study contact set: choose body pairs in the Motion setup or with the `motion_set_contact_pair` action. The study ends at the last frame before a chosen pair touches, and the message names the two bodies and the time. The check uses the triangle meshes of the bodies (made with 0.002 mm chord tolerance): a mesh gap under 0.005 mm always counts as contact, a gap from 0.005 to 0.01 mm can count, and a larger gap does not. Between two frames the bodies are taken to move on one screw path against each other. The study is refused when a chosen pair touches or overlaps at the start, when a chosen body is missing, in the exploded view, and when the check cannot decide (too much turn in one time step, or bodies that move close together for long). Pairs outside the set are not checked. Bounce, resting contact and sliding contact are not supported.
- `Sketch2d::add_conic` (library function only, no app button yet): a conic curve from `start`, `apex`, `end` and `rho` (0.001 to 0.8), stored as a rational quadratic spline. Below 0.5 is an ellipse arc, 0.5 a parabola, above 0.5 a hyperbola. Sharper curves are refused because their volume comes out wrong. An apex on the chord and points closer than 0.000001 mm are refused. A curve only about a micron high or long can measure a wrong volume, as other splines do.
- Curvature sketch constraint: a spline meets a spline, line or arc with one tangent line and one signed curvature. Join the two ends with a coincident constraint first. It includes tangency, so do not add Tangent as well. Refused: line or arc pairs without a spline, circles, ends joined twice, and a solve that folds one curve back onto the other. If the sketch does not solve, you get an error and nothing moves. The app then does not keep the new constraint.
- `press_pull` feature: another name for `offset_face` (`face`, `distance`). It moves a face only; use `fillet` for edges and `extrude` for profiles.
- `emboss` feature: a rectangular patch (`width` measured on the face, `height` along the axis, `depth`) wrapped on an outward cylindrical `face` around the point `at`, raised, or sunk with `cut = true`. The patch is refused when an edge of the face (a hole, an end or another feature) lies under it or touches it, and when the result does not match the exact volume and area within one millionth of the patch, plus rounding on very large bodies. Refused also: a patch that crosses the face seam, a flat or inward face, a body whose volume and mesh do not agree, and a second patch beside the first at the same height. No profiles or text yet, and no app UI.
- `coil` feature: round wire (`section_diameter`) wound as a helix (`coil_diameter`, `pitch`, `turns` up to 100, `right_handed`) from `center` along `axis`. Turns closer than 0.003 mm are refused. A coil is a body of its own: it cannot join, cut or replace a body. Holes and cut patterns on a coil body are refused. Other cuts, unions and patterns made later with a coil body depend on the kernel: they can be wrong, sometimes with no warning, or take very long, as with `pipe`. No app UI. The mesh volume check is skipped for swept surfaces longer than about 20 turns ("volume not checked").
- `pipe` feature: a circular solid or hollow pipe (`outer_diameter`, optional `wall_thickness`) along one straight line (`end`) or one circular arc (`arc_center`, `arc_axis`, `arc_angle`). Impossible dimensions and unsupported parameters are refused.
- New feature kind `split_body` (`target`, `new_body`, `plane_origin`, `plane_normal`; no app UI): splits a planar-faced solid by a plane into two bodies; the side the normal points to stays in `target`. Curved, holed, hole-role, open-shell and sheet-metal bodies, planes that miss or only touch, and cuts giving more than one piece on a side are refused.
- A `scale` feature (`feature 2 scale "S" body=1 deps=1 { factor = 2 }`) scales one body uniformly about `center` (default the origin) by a finite, positive, unitless `factor`; faces keep their persistent names. A factor other than 1 is refused on a body with sheet-metal flat pattern or tapped-hole data. No app UI.
- Sketch `Collinear` constraint (both ends of the second line lie on the infinite first line), in the app constraint tool and overlay. A solve that would collapse either line to zero length is refused.
- `calibr_sim::estimate_uniform_stretch_thickness` (`calibr forming thickness`): average formed sheet thickness `t * A_sheet / A_formed` for a male forming tool in a rectangular clamp frame. It is an estimate not compared with real parts and gives no local or minimum thickness; female tools, undercuts, through holes and several bodies are refused, and tool self-intersection is not checked.
- `calibr_features::kernel_forming_tool` and `calibr_sim::forming_draft_check` (`calibr forming tool` and `calibr forming draft`): a forming tool is the part scaled by `1 / (1 - shrink_percent / 100)` about a given origin, and the draft check takes the caller's minimum draft angle and pull direction.
- `calibr_cam::drill_cycle_for_hole` maps an extracted B-Rep hole to one peck drill step with a library twist drill of the same diameter and enough flute length, or returns the reason it is not drilled.
- `calibr_cam::check_lathe_collisions` (library only): tests a G18 turning path against a caller-given chuck face and radius. An empty hit list means not checked, not safe: insert outline, holder, turret, tailstock, stock and the first approach are not modelled.
- `calibr_cam::drop_cutter_tip_z` and `calibr_cam::generate_raster_finish` (CPU; command line access is `calibr finish raster`, no app or AXP access, no GPU, adaptive sampling or pass linking): exact drop of a ball or flat end mill on a closed outward triangle mesh, and X raster finishing over its XY bounding box. It is for finishing pre-roughed stock only, does not check stock, fixtures or table, relies on the machine starting high for the first G0 approach, and leaves more stock on slopes and walls than on horizontal faces; other tools are refused.
- `calibr_cam::generate_waterline` (CPU; command line access is `calibr finish waterline`, no app or AXP access): constant-Z finishing with a ball end mill around one closed convex boss whose only downward faces lie at the mesh bottom; other meshes and tools are refused. It assumes roughed stock, does not check stock, fixtures or table, and does not finish flat tops.
- The CAM Tools tab can load a cutting data file (JSON rows of `source`, `tool_kind`, `material`, `diameter_min_mm`, `diameter_max_mm`, `vc_m_min`, `fz_mm`, with `tool_kind` such as `FlatEndMill`; none are shipped) and, from a typed material, flute count and optional maximum spindle speed, shows the advised spindle speed and feed with the row's source. Confirm writes them to the selected tool only.

### Fixed

- Sketch: a solve could report success while a constraint was still unmet (a Tangent added at a sharp corner, or a dragged tangent joint left open). Such a solve is now an error that moves nothing; a refused constraint, dimension edit or finish leaves the sketch as it was, and the app does not keep the new constraint. A sketch that holds an unmet constraint cannot be finished until you remove or change it.
- A profile with a hole that touches the outline or another hole, at a point or along an edge, is now refused (inline profiles and drawn sketches); some built a wrong volume with no warning. A drawn sketch is refused as a whole, whatever `region_index` is, and a few that built the right volume (a hole along one edge) are refused too. Not checked: a hole drawn with lines that cannot be told apart from the other lines (they were not drawn one after another and more than two lines meet at a corner, or a line of the hole runs past its corner onto another shape), and a touch on an ellipse or spline that the profile does not split at. Known faults: a line drawn twice on itself can cause a false refusal, and a hole circle drawn twice inside an outline that runs past a corner onto another shape can still build a wrong volume.
- A block cut (a `box`, or a rectangle `extrude`) flush with the body and across a round face on the -X, +Y or -Z side, such as an obround slot cut through or from the bottom, could run with no end. Calibr now makes such a tool reach 1 mm past its flush faces, which removes the same material. Known limits: a slot cut from both faces can still be refused with "wall or slit", and a full obround cut from both faces can take about two minutes to get that error. Not changed, and still able to run with no end: a cut flush with a pocket ceiling inside the part, a patterned or tilted cut, a cut that is not a rectangular block, and any part with a face that is not flat or cylindrical (such as a countersink or a fillet on a round edge) or an edge that is not a straight line or a circle.
- `coil`: the two end faces could swap names when `turns` changed (for example from 2 to 2.5), so a feature built on one end moved to the other. The ends are now `cap_start` and `cap_end` and the wire is `side:0`. A file made before this change that used `side:0` or `side:1` for a coil end, or `side:2` for the wire, must be edited.
- `nurbs_sweep` and `nurbs_loft`: `side:0` and `side:1` could swap ends when the path or sections changed direction, so a feature built on one end moved to the other. For faces, `side:0` is now the start end, `side:1` the far end and `side:2` the wall. For edges, `side:0` is the start rim, `side:2` the far rim and `side:1` the seam. This covers solids with one wall and two ends; other shapes are named as before. A saved file that used these names on a part whose ends had swapped now points at the other end, so check it.
- Sketch: two constraints in conflict on one line (for example Horizontal and Vertical) could report success and erase the line. Such a solve is now an error that moves nothing, and a geometric constraint added from the app is then not kept. In rare conflicts, or with a length of 0, a line can still come out a few millionths of a millimetre long.

- `offset_face` that shrinks a cylinder boss no longer leaves a ring-shaped skin about 0.001 mm thick over its flat ends.
- A cut or join whose faces are flush could leave a wall, lid or slit of one to three thousandths of a millimetre while `check` said OK (for example a revolve cut flush with the top face, or an obround slot made from two round pockets and a box). Every join, cut and hole feature is now inspected (not the booleans inside `.f3d` or FreeCAD import or the frame tool) for new walls or slits of 0.0029 mm or less between faces that are planes, cylinders, cones, spheres or tori (not NURBS faces). Such a result is refused, also when it was typed that way, except for the known fault below; make the cutting or joining body reach past the face it meets. Where faces are flush, Calibr may move the second body by up to about 0.001 mm to build the part, so a size can differ by that much. A wall that thin already in the body does not block later features. A result that cannot be meshed is not inspected. Known fault: when the kernel cannot build a flush cut or join directly, a wall or slit typed thinner than about 0.001 mm can disappear with no message, and one typed at about 0.002 to 0.0029 mm can change size by up to 0.001 mm. Some typed slits are refused with "expected 1 solid, got 2".
- A drafted `extrude`/`cut` now measures `draft` from the sketch plane when it runs along the negative normal (auto-flipped blind cuts, ThroughAll, UpToFace, UpToVertex, OffsetFromSurface, also with `direction2`) and in symmetric ThroughAll; before, such cuts came out undercut, narrow at the opening and wide at depth. A circle drafted in both directions to the same side of the sketch plane is built when one of the two tapered shapes holds the other; when the two would leave a step between them, the extrude is refused (use two extrudes). Parts that relied on the old shape change. Newly refused: `neg_depth` above 0 together with a nonzero `draft`, and a drafted circle that tapers exactly to a point when cut against the sketch normal. Some drafted rectangle cuts that only touch a face and remove nothing now fail; before, they left the body unchanged. A circle whose inner taper would close to a point is now built from the outer taper, when that taper holds it. The sketch frame of a face made by a drafted cut can move, so check a hole or sketch placed on such a face. Some drafted rectangle booleans still fail.
- Inputs that silently built different geometry. `cylinder` now reads `origin` as the base-circle centre and refuses it together with `plane`, `plane_origin`, `plane_offset`, `z`, `offset`, `center` or `center_uv`. Feature kinds other than datum and surface kinds refuse `origin`, `orgin`, `orign`, `origine`, `position`, `pos`, `location`, `at`, `center`, `centre`, `base_center`, `min` and `plane_origin` (any letter case) when they would not read it; other unknown keys are still ignored, and FreeCAD imports that write `position` on a feature may now be refused. Self-intersecting or pinched inline polygons, hole loops that cross the boundary or each other, drawn closed chains (two segments per joint) that cross themselves, and crossing planar point or sketch sections of `nurbs_sweep`, `nurbs_loft`, `loft_surface` and `sweep_surface` are refused. Not checked: drawn chains that only touch or branch, a single spline crossing itself, crossings along shared collinear runs, holes wholly outside the outline or inside another hole, non-planar sections, paths, rails, `pipe`, contour flange, rib and boundary-surface curves.
- `offset_face` on a curved face no longer returns wrong solids: it now works only on a full cylinder between flat faces normal to its axis, a plain frustum, a whole sphere or torus, and a single untrimmed open NURBS surface, and refuses everything else (including blind-hole enlargement, edits with other faces in or too near the swept space, partial cylinders, fillets and cones with a tip) with an `OffsetFace refused` error. Files that relied on a refused case now fail to regenerate.
- Features that would silently discard an existing body are now refused, naming the feature and body: `sphere`, `cone`, `torus`, `wedge`, `prism`, `text3d`, `import`, sheet base and contour flanges and loft/sweep surfaces onto a live body; `boundary_surface` onto a live non-surface body; `group`, `surface_knit`, patterns and `mirror` writing over an unrelated live body. `cut`/`mode = cut` is refused on the kinds that perform no boolean. A feature held back by `deps` or by wave scheduling can no longer be overtaken by a later one that touches the same body. `.f3d`/FreeCAD imports that put every feature on `body=1` may now report this refusal.
- The Motion study now honours the lower and upper limits of bounded assembly joints: the run ends at the last step inside them and says which joint, limit and time. Bad limits, or a motion entry that no longer matches its joint, refuse the run, and `SimRunMbd` (mates only) refuses while such a joint exists. Bounded joint pivot and axis are now read in the child part's frame.
- Scaling a solid now also scales the 2D face curves of planar, cylindrical and conical faces; before, a scaled cylinder reported a wrong volume.
- B-Rep CAM feature extraction no longer deepens shallow holes or thin parts to 0.5 mm: hole depth and part bottom are the real geometry, so drilling, contouring and pocketing stop there. Through pockets in parts thinner than 0.5 mm are now found.
- `post_process_gcode` and `post_process_with_template` now refuse any program with a lathe (G18 or turning) operation; before, they wrote radius X words under a mill header. The safety gates report such a program as not checked, with no G-code.
- The draft check (`calibr dfm`, the app DFM lint, AXP hygiene warnings) now uses signed draft from exact surface normals on every face: a negative draft is an undercut (and also below the limit, except on a face that looks straight down), curved walls and shallow slopes are no longer skipped or misread from facets, faces hidden under an overhang are flagged, and a non-finite pull direction is an error. The `measured` value of an undercut finding is now the signed draft in degrees (it was a cosine). A body that AXP cannot check is reported as "not checked". `calibr_sim::design_advice` (library only) returns the same draft findings. Known limit: a shadow narrower than the tessellation chord tolerance (0.05 mm) on a curved face can be missed.
- The rapid-into-stock check now starts each operation where the previous one ended, so a first rapid that leaves a deep cut without a retract is refused (`calibr cam`, the app, AXP and `calibr_py`); before, it was not checked. The simulation also sweeps a feed move that opens an operation from that position.
- `calibr_py.post` now raises `ValueError` with the lint warnings, and returns no G-code, when the safety lint fails; before, it returned the G-code with a failed report. The lint reads the G-code text (rapid height against `min_rapid_z_mm`, spindle and coolant state, workplane balance); It also raises on a rapid or drill approach into stock (same check and cell size as `calibr cam`), and on programs that check cannot judge: any non-XY operation, or any tool axis off +Z (before, G-code with `B` and `C` words came back). `post` does not check flute length (`setup_sheet` does, within its limits). Known limit: material narrower than a simulation cell can be missed.
- The app now refuses, with a reason, to open an SVG with no closed shapes or a view-only STEP with no solid bodies, and keeps the current document; before, the SVG cleared the view and reported success, and the STEP replaced the document with a blank one.
- The app now refuses to open a mesh file in which no body has a triangle and keeps the current document, instead of replacing it with a blank one. Empty bodies among good ones are skipped with a warning, and bodies that are shown but cannot be mesh-edited are counted in a warning.
- `calibr cam --indexed` now refuses, and writes nothing, when an operation may cut deeper than the tool's flute length ("may cut deeper than flute length"). The depth is a conservative bound measured against the uncut box stock, so material removed by earlier moves is ignored and a stepped-down path that passes without `--indexed` can be refused.
- A program whose rapid move, or drill cycle approach to its R plane, enters stock still present at that moment is now refused and nothing is written: app CAM generation, `calibr cam` (with `--indexed` too) and AXP `calibr.cam.generate`. The reason names the operation, the position and the depth. Exact touching is allowed. Typical fixes are facing before the operation, a lower stock top or a smaller stepover. Tilted-axis rapids are reported as not checked. Known limit: material narrower than a simulation cell can be missed.
- A Safe Z typed in the app CAM panel is now kept and used; with automatic stock it was reset to the part top + 10 mm before every generation. Generation (and Simulate) now refuses, with no program or G-code, a Safe Z lower than 2 mm above the higher of the stock top and part top, instead of raising it. A Safe Z that was never typed is the part top + 10 mm, raised to stock top + 2 mm when the stock is taller. This covers Safe Z only: pocket and drill moves between depths can still rapid into stock that stands above the part.
- The app CAM panel (Generate, Simulate and the toolbar and sidebar commands) and `calibr cam` now refuse a part with more than one body, hidden bodies included, and write nothing; they used to machine the first body and ignore the rest.
- App automation actions no longer report success when CAM posting is refused: `cam_set_dialect`, the "Post G-Code" toolbar tool and the NC program palette command return `posted: false`, `blocked_reason` and the reason as the message, and `cam_simulate_stock` adds `passed` and `blocked_reason` beside `gouge_passed`.
- The app CAM panel now refuses 2D Contour and Adaptive Pocket on any part with a curved face or edge (a drilled hole counts), and 2D Contour on a part that passes the outline by more than the gouge limit. Disable the operation to generate the rest.
- Tilted 3+2 indexed G-code (any non-zero A, B or C) is now refused with a reason, and nothing is written, for every dialect (Fanuc, Haas, Siemens, LinuxCNC and GRBL), because the post has no verified tilted-plane command. Untilted output is unchanged. The impeller benchmark reports G-code posting as refused and writes no `.nc` files.
- The "boundary face recovery diverged" mesh error now names the run's global mesh edge size and suggests trying a smaller edge size (which may not help); the error kind and all meshing results are unchanged.
- `calibr cam --indexed` now fails, and writes nothing, when the shank or holder, or the flute on a rapid, hits the finished part on the modelled toolpath. A passing run says so and lists what is not checked: uncut material, machine retracts, rotary index moves and the controller tilted-plane transform.
- The app CAM workbench discards the generated program, simulation, verification and G-code when an operation, tool, stock, work offset, WCS origin or Safe Z changes, or an operation or tool is added, so a stale program can no longer be posted. Simulate builds a new one.
- AXP `calibr.cam.generate` and app automation CAM now face the stock and contour the outline with no allowance (no ball-end finish), run the safety gates `calibr cam` runs, and write nothing when a gate fails or cannot judge, or when the part has more than one body. Parts with pockets or holes, or with any curved face or edge (arcs, circles, splines, fillets), are refused for now, as are parts that pass the contour outline by more than the gouge limit, so only plain prismatic parts are written.
- The app no longer posts CAM G-code when a collision or gouge check failed or did not run for any operation (non-XY operations are not checked, so they block posting); it says why.
- `calibr export` and `calibr convert` now fail, and write nothing, when Calibr could not open and regenerate the history-free STEP they would write, so a sphere read from IGES, or multi-body STEP output (two or more solids or surfaces), is an error; STEP written with Calibr history is not checked. `calibr export` into a directory that does not exist now creates it.
- `calibr heal` now fails, and writes nothing, when Calibr could not re-import the STEP it would write, such as two bodies from a file without Calibr history. A file with Calibr history is checked the same way when the healed result has an open surface, so a solid with an open shell, or two open shells, is now refused.
- `generate_chamfer_2d` (library only) no longer sweeps an arc into the part at concave corners; it mitres them. A profile too tight for the tip offset, such as a parallel-sided notch narrower than twice the offset or a wall step shallower than the offset, is now refused.
- `calibr check` prints a warning, and still passes, when a body's volume is not reliable.
- Import of FCStd, f3d/f3z, 3dm, STL, OBJ and 3MF no longer replaces geometry with placeholder or bounding boxes: AXP `calibr.io.import` and `calibr convert` of 3dm to `.calibr` build the real solids, 3MF units are applied, and anything that cannot be built is an error that names it (open, non-manifold or multi-shell meshes, surfaces, unsupported objects, missing dimensions). The app refuses a partial FCStd, f3d or 3dm import and keeps the open document. 3dm imports warn that millimetres were assumed. Partial FCStd primitives (angle settings) and moved or rotated `App::Part` or `App::LinkGroup` containers are refused, including by `calibr convert`. A solid built from an f3d timeline is refused when a feature has a setting that is not applied or cannot be read. A closed mesh with facets finer than the sewing tolerance imports as its own triangles. Known limit: a closed mesh that passes through itself is imported as a solid without a warning.
- `calibr cam` and the Python `setup_sheet` call fail a program that leaves material uncut, and report "not checked" (never a pass) for parts the check cannot judge, such as undercuts, side holes, chamfers and fillets. `calibr cam` then writes no file. Leftover no position of the tool can reach (at a sharp inside corner, or within one tool radius of where it cut) and declared stock allowance pass with a note. `--indexed` output is still written and marked unchecked. The app CAM panel does not run this check. Known limits: a smaller rest pass that visits only some corners of a pocket cleared by a larger tool still passes, and leftover narrower than a simulation cell can be missed.
- Names in every browser tree that do not fit end in "…" (sketch dimension and constraint rows keep both ends); rename, search and export use the full name.
- The assistant panel shrinks to the window instead of covering the status bar.
- Long model trees scroll instead of hiding feature rows.
- A CAM operation with no tool shows "Pick a tool" instead of 0, without a Confirm button.
- Surface, Sheet, Inspect, Direct, Drafting and Sim/CAM toolbars move commands into More on narrow windows instead of running under the right panel.
- A dimension added with the DIM command shows one label; the second callout is gone and no longer stays behind after the constraint is deleted.
- A drawing dimension below a view no longer prints over the view label.
- STL, 3MF, OBJ and GLB export asks first when a body's kernel volume and the triangles being written differ by more than 1 % or cannot be compared: the app and web download show the percent and offer export or cancel; automation, the slicer playbook and `calibr convert` stop unless the call sets `allow_volume_mismatch` (`--allow-volume-mismatch`; the playbook and trajectories cannot).
- Volumes and masses show "volume not reliable" with the mesh value beside the kernel value when the two differ by more than 1 %, and "volume not checked" when the surface mesh is open or missing. This covers the app inspectors, measure, BOM, diff, patch preview, optimizer and design study, AXP and MCP results, CLI reports and the web studio. Kernel values are unchanged; centre of mass and inertia are not checked.
- An unknown material name is an error that lists the valid names, not a silent fallback to steel: headless and app-hosted optimize (body, study and `material` inputs), `calibr.material.assign` and the app's material actions. A non-string `material` in optimize is refused.
- App-hosted AXP tools see the active document after a tab switch, open or failed rebuild, and a call or assistant turn that started on an earlier document no longer writes into the new one.

### Added

- A Save Library button in the app's CAM panel writes the tool list to a `*.calibr-tools` file. A list that does not load back (an invalid tool, a repeated or zero id, or no tools) is refused and nothing is written. The file is swapped in atomically, so a failed write leaves the old one; a target you cannot write or a dangling link is refused.
- The app opens and saves `.step` and `.stp` as the document: a file with Calibr history opens for editing, plain STEP opens as an editable import with the reason shown, and Save writes STEP through `save_step_file`. The default name of a new part ends in `.step`.
- `calibr_features::open_step` and `save_step`: a STEP file holds its AP242 geometry plus one `CALIBR1` Part 21 comment with the Calibr document, keyed by the geometry hash. A file without a matching history opens as geometry only, with the reason.
- A document can hold a STEP body. `step_payload "<id>" "<encoded STEP text>"` stores the text, and `feature "<name>" import body=<n> payload="<id>"` imports its closed solid into the body (loose surfaces stay as a surface body; two or more solids are refused). The import is cached by payload hash. `calibr_model::encode_payload` and `decode_payload` convert the text.
- A Face operation in the app's CAM panel. It faces the stock from its top down to the part top.
- `calibr.cam.generate` takes `tool_library_path` and `tool_id`. The library tool replaces the built-in endmill; its diameter and feed cannot be overridden in the same call.
- Offset pocketing with islands, `generate_pocket_2d`, using the `cavalier_contours` crate. Library only. Corners sharper than the tool radius keep stock and are not reported.
- A spindle limit for feeds and speeds advice (`limit_spindle`, and `max_rpm` in `calibr_py.advise`): the speed is capped and the feed drops with it, keeping the feed per tooth.
- `calibr_py.advise` (feeds and speeds from caller-supplied table rows) and `calibr_py.setup_sheet` (safety gates plus setup sheet).
- Chip break, tap, bore and fine bore hole cycles (`generate_hole_cycle`, `DrillCycleKind`). Only the Fanuc and Haas posts output them; the other posts return an error. The codes are not checked against any controller manual. The safety lint now counts `G73`, `G76`, `G84`, `G85` and `G86` as cutting moves.
- 2D milling strategies in `calibr-cam`: `generate_face`, `generate_slot`, `generate_trace`, `generate_engrave`, `generate_bore`, `generate_circular`, `generate_thread_mill` (right-hand internal) and `generate_chamfer_2d` (outer edge). They are library functions only; the app has no buttons for them yet.
- `calibr-py`, a Python module built with maturin, with `regen(path)` returning the same fields as `calibr regen --json`, and `post(template, dialect, program, min_rapid_z_mm)`, returning G-code and its safety lint report, and `tool_library(text)`, returning the tools and canonical text of a `*.calibr-tools` file, and `face_points`, `anchor_at` and `resolve_anchors` for drawing anchors picked by 3D point.
- The CLI reads and writes STEP. `calibr` commands that read a document accept `.step` and `.stp`, `calibr new part.step` writes STEP, and `convert` and `heal` keep a file's Calibr history when they write STEP. A file that is not a Calibr document is copied to a backup before it is overwritten. `calibr export --geometry-only in.step out.step` writes the geometry of a single body with no history.

### Changed

- With a tool library (`*.calibr-tools`) loaded in the app's CAM panel, no operation gets a tool on its own. An operation seeded or added after the load refuses to generate, naming it, until the user picks a tool for it. Loading a library, editing a tool or picking an operation's tool drops the generated program, simulation and posted G-code. Without a library, CAM behaves as before.
- `calibr.cam.generate` with `tool_library_path` requires `tool_id`; it no longer defaults to tool 1.

- The default static FEA preconditioner is Chebyshev (`StaticSolverConfig::default` and `calibr fea --preconditioner`), with the same 1e-10 tolerance and 4000-iteration cap. On the J3 bracket Jacobi failed at 4 mm and 2 mm while Chebyshev converged; on an 8 mm mesh Chebyshev is about 40% slower. Pass `--preconditioner jacobi` to restore the previous default.
- The AXP export, G-code and drawing tools keep a copy of a `.step`, `.stp` or `.calibr` file they replace when the bytes differ.
- The AXP `import_file` tool and `calibr_py.regen` open `.step` and `.stp` files through `open_step`: the Calibr history is used when it matches. A geometry-only open adds `history_notice` with the reason to the result. An assembly, or two or more closed solids, gives an error.
- `calibr_features::save_step` returns `SavedStep { text, warning }`: an unedited STEP import keeps its original bytes plus the `CALIBR1` comment, a document that does not evaluate saves the geometry of its last good feature with the error as `warning`, and `save_step_file` writes atomically and keeps a `.step.bak` copy before the first overwrite of a file Calibr did not write. An outside edit keeps the old history as `CALIBR1-OLD`.
- CAM pocket detection no longer reports a blind pocket a second time down to the part bottom, or a boss as a pocket. Both made Adaptive Pocket cut into the part.
- The app and `calibr.cam.generate` refuse a pocket with any surface above its floor and inside its outline, such as a ledge, rib, boss, sloped wall or overhang.
- Adaptive clearing fails when its path would leave the pocket outline, which happened on L, U and other concave shapes.
- Adaptive clearing reaches the middle of filleted and chamfered pockets; it stopped after the outer pass and left them largely uncut.
- The app clears the old CAM program and G-code when geometry changes or Generate fails.
- Drilling refuses a hole with material in the drill's way, such as a blind hole that opens on the bottom face, or a partial or tilted bore.
- Drilling no longer joins separate coaxial holes, treats rounded corners as holes, or rapids below the stock top.
- The app sizes one drill per hole diameter, gives each its own tool number, and refuses a chosen drill that is larger than a hole.
- The outer contour is skipped, and listed in `skipped_operations` or refused by the app, when the part extends past the outline it follows.
- The outer contour is now skipped over a thin web inside an edge notch, which it cut through before.
- The outer contour no longer cuts into inside corners, as on L and U shaped parts. It is refused where the tool does not fit, and the app refuses the inside side on the outer outline.
- The app no longer gives two different tools the same tool number (auto drills in several operations, and the ball tool made for Parallel Finish).
- `calibr.cam.generate` lists pockets with no depth and holes of 0.2 mm or less in `skipped_operations`.
- CAM now says when it leaves something out: side or tilted round faces, half-round walls, and inside corners lost when no flat face gives the outline.
- A refused inside contour now says it is a contour, not a pocket.
- The outer contour tries other entry edges before refusing an outline, so filleted parts are no longer refused only because of where the tool would enter.
- CAM still machines the first body only and does not check the others.
- The app's CAM message names any operation that was not generated, and is shown as an error when there is one.
- `calibr.cam.generate` lists each pocket or drill operation it could not generate in `skipped_operations`. Before, they were dropped without a word.
- Dexel simulation now returns an error for a tilted tool axis unless the tool is a flat, bull-nose or ball end mill. This includes drills, which before gave a wrong result without an error.

### Fixed

- While the app has a tool library loaded, automation `cam_generate` and app-hosted `calibr.cam.generate` without `tool_library_path` refuse and write nothing; generate from the CAM panel. A queued CAM job now writes its file only when it is applied, and writes nothing if it is stale.
- `calibr cam` runs the lint, gouge and collision safety gates on every non-indexed run, not only with `--setup-sheet`, and writes nothing when one fails. The gates now also fail an operation where one move cuts deeper than the flute length, and arc moves are sampled finely enough that a shank smaller than the cutter is no longer reported as a collision. Indexed output reports that the gates were not run.
- STEP import no longer fails when a fitted pcurve needs more than three refinements, or bulges just past the edge of a NURBS surface.
- STEP import no longer deletes real faces as slivers: round faces without a seam edge, and flat faces whose hole is listed first.
- STEP import adds the missing seam edge to round faces, so solids that use them import closed. A full circle now starts at its vertex.
- `calibr fea --material` rejects an unknown name with an error that lists the valid names, instead of silently using steel. The default (no `--material`) is still steel. `--export-inp` decks now request node displacement and element stress output, so CalculiX writes a `.frd` with results.

### Fixed

- STEP import no longer merges a part representation's copies into one body when a draughting view maps it, and a STEP file whose `DATA` keyword is followed by a space, comment or line break before `;` can be saved. Expression depth errors quote only the start of the expression.

## [0.17.0] - 2026-12-17

### Added

- Support for AXP protocol 1.0.0 across the desktop automation server, headless server, and CLI client, with automatic fallback to protocol 0.2.0 for older endpoints and structured error reporting.
- Workspace read and write capability checks on CAD import, export, drawing export, CAM toolpath export, and file listing, plus artifact downloads and live progress updates for fluid, rigid-body motion, and CAM jobs.
- New `calibr axp` server flags: `--min-protocol-version`, `--state-dir` for persistent sessions and on-disk artifacts, `--reattach-window-secs` for job reattachment, and `--socket` for Unix domain socket hosting.
- Streaming progress waiting for long-running jobs and direct-to-disk artifact downloads in the desktop automation CLI client.
- Tetrahedral mesh quality optimization and medial seeding for improved volume mesh element quality in structural simulation.
- WebGPU viewport rendering, background worker synchronization, a light theme default, and SIMD-accelerated WebAssembly builds in the browser sandbox.

### Changed

- Updated capability input validation to use shared JSON Schema checking, capped loopback HTTP request bodies at 8 MiB, and set protocol 1.0.0 as the minimum default for loopback and desktop automation servers.
- Desktop automation and assistant servers now bind their local ports before publishing discovery manifests and shut down cleanly on close.
- Improved 3D viewport rendering performance through environment panel caching, raster buffer reuse, and backface culling.
- Refined simulation mesh target edge sizing for thin-wall geometry.

### Fixed

- On Windows, the desktop app and viewport capture use DirectX 12 unless `WGPU_BACKEND` is set, because the Vulkan path crashed on a tested NVIDIA/Intel laptop. The app restarts itself once to apply it.
- `calibr fea --study modal --backend cuda` runs on the CPU at every model size, because femr's CUDA modal solve is much slower than CPU. The report's `backend` field shows `cpu` in that case.
- Marked CAD file export as a mutating operation and rejected absolute or parent-directory traversal paths when listing workspace files.
- Fixed viewport grid line rendering artifacts and null clip-range handling in saved view settings.

## [0.16.0] - 2026-12-16

### Added

- `calibr-studio-core` and `calibr-web` provide an interactive browser CAD sandbox with five parametric samples, ViewCube navigation, analytical section planes, FP64 linear static FEA contours, four-view ISO A3 drawings, and STEP or STL export.
- `scripts/ci/build_web_wasm.sh` and the Pages workflow build and deploy the `calibr-web` WebAssembly bundle to GitHub Pages.
- `calibr-assembly` exposes `HardwareDimensions` and `resolve_hardware_dimensions` for exact ISO and ASME fastener dimensions from the catalog tables.
- The Insert Assembly Component inspector renders an isometric 3D preview, a dimensioned 2D orthographic drawing, specification badges, and inch length expression evaluation for all fastener families.
- Motion setup adds per-body ground-pin toggles, auto-grounds base bodies, aligns rigid-body joints with assembly transforms, and preserves world-space joint anchors when changing parent or child bodies.
- `calibr-axp` adds `UiClick`, `UiType`, `UiSelectOption`, `UiKeyPress`, `MotionSetBodyFixed`, `ToolSetupSetParam`, and `ToolSetupApply` actions alongside `min_fos_lt`, `min_fos_ge`, `explode_factor`, `tempo`, and `doc_title` trajectory controls.
- Trajectory compilation supports `--tempo` playback scaling, strict interactive validation, 3D viewport mate picking, live UI replay, and animated exploded views and motion playback across the new optimization and assembly tutorials.

### Changed

- Concentric assembly mates probe host bore endpoints to seat coaxial fasteners flush, and exploded views separate horizontal sleeves and fasteners along world X while vertical bolts lift along Z.
- The Motion workspace renames Run MBD to Run Motion, compacts the Motion panel and timeline controls, and closes the docked timeline when leaving Motion without an active job.
- Browser lists and virtual trees remove duplicate standard codes and suffixes and tighten row spacing.

### Fixed

- `calibr-sim` guards mesher timing and trace environment reads for `wasm32` targets so volume meshing runs in browser builds.
- Simulation meshing, live FEA, parametric design studies, and Assistant optimization share unified target edge sizing while `calibr-study` computes peak von Mises stress from nodal tensors.
- FEA scalar colorbars compare safety factors against `fos_threshold`, geometry edits and empty-document undo or redo clear stale legends, and headless simulation meshing runs synchronously.
- Assistant review cards pin above the chat composer, hide duplicate safety-factor rows, format arrows consistently, restrict the Back to properties button on narrow drawers, and fall back to `sketch_json` in document diffs.
- Document tabs preserve width when clipping long titles, focused unit inputs keep active user edits across re-renders, viewport toasts hide while the Assistant drawer is open, and model snapshots retain inserted assembly components.
- Assembly mate resolution breaks face alignment ties toward the target direction and applies distance mate flips directly.

## [0.15.0] - 2026-12-15

### Added

- `calibr-ai` adds `OptimizeGoal`, `FeaMetricSnapshot`, and `parse_optimize_goal_from_prompt` for typed safety-factor, displacement, and mass optimization goals with unit normalization.
- `calibr-study` adds a deterministic closed-loop CAD and FP64 FEA optimizer (`run_closed_loop_optimize`) with physics warm-starting, bracketed bisection, multi-variable fallback, and cancellation support.
- `calibr-axp` registers the `calibr.sim.optimize` capability and `StudioAction::AssistantOptimizeDesign` action for headless dry-run optimization and live Studio review staging.
- Assistant review cards display before-and-after FEA metrics (`Min FOS`, `Peak VM`, `Max Disp`, `Mass`) and run optimization asynchronously off the UI thread with atomic approve, discard, and undo.
- Feature Builder adds live 3D drag handles for Blind Extrude, Cut, Fillet, and Chamfer with real-time dimension readouts and unit-formatted commit values.
- `calibr-view` adds 26-zone ViewCube face, edge, and corner snapping with hover highlights, drag-to-orbit promotion, and GPU section-cap caching.
- Studio wires file shortcuts (`Ctrl+N`, `Ctrl+S`, `Ctrl+Shift+S`, `Ctrl+I`, `Ctrl+W`, `Ctrl+,`), TopBar Preferences controls, and persisted recent files and settings.

### Changed

- Assistant ghost-diff previews live in `CopilotState::preview_ghost_bodies` via `LiveFrameOverrides` and tessellate post-patch B-Rep geometry using the active material density instead of mutating scene bodies.
- Live orbit, hover, ViewCube hover, and gizmo drag ticks update `LiveOverridesOwned` without cloning `ViewportSnapshot` or rebuilding unchanged overlay caches.
- GPU 2D overlay rendering emits thick and dashed strokes for lines, polylines, and circles and draws a circular triad center hub to match CPU rendering.

### Fixed

- Non-undo CST edits and config switches invalidate staged ghost previews and flag revision conflicts.
- Multi-tab close and `Ctrl+W` prompt before discarding dirty edits, and text inputs and blocking modals suppress background modeling, undo, redo, and tab shortcuts.
- Workspace switches clear stale Feature Builder gizmo handles and cancel active drags, and candidate FEA surface tractions exclude fixed-node triangles.

## [0.14.0] - 2026-12-15

### Added

- `calibr-view` adds `LiveFrameOverrides`, `render_to_texture_view_with_overrides`, and `hit_test_viewcube` for zero-copy live camera, hover, and preview rendering and interactive ViewCube snapping.
- GPU 2D polygon fills triangulate hole cutouts with Eberly hole bridging and ear clipping to match CPU even-odd rendering.
- Simulation browsers add dedicated Thermal BCs, Contacts, Bolt Preloads, Design Studies, and empty-study collections with single-object inspectors, load and support draft cancel or apply bars, and study-switch confirmation.
- The collapsible lower panel adds tabbed Jobs, FEA Convergence, and Motion Timeline views toggled from a clickable status-bar Jobs button.
- Assistant patch staging evaluates a live B-Rep preview diff to display added and removed ghost geometry in the viewport, and narrow layouts add a Back to properties button.
- The File menu adds Recent files and a Preferences popover, open tabs disambiguate duplicate filenames with parent folders, and Render Studio PNG export opens a native save dialog with resolution readout.

### Changed

- CPU ViewCube and corner triad overlays scale by `dpi_scale`, and 2D callout pills clamp inside viewport bounds and separate vertically to avoid overlaps.
- CAM G-code post-processing now requires a passing dexel and gouge verification run before emitting NC output.
- Motion playback ticks run at the studio root so lower-panel timeline playback continues when the right inspector is closed.

### Fixed

- Assistant ghost preview bodies are excluded from mesh exports, mass properties, and BOM generation and are cleaned up on undo, redo, save, import, and document switches.
- Simulation multi-physics browser edits refresh 3D viewport overlays immediately, and `sync_bridge` tracks Simulation workspace entry and progressive path-tracer samples.
- Headless screenshot CI no longer installs system JetBrains Mono fonts that conflicted with bundled Orlo font checks.

## [0.13.0] - 2026-12-15

### Breaking

- `calibr-view::RenderConfig` adds `dpi_scale` and drops `Eq`, and `CadScene` and `SelectionState` add `overlay_revision` and `hovered_faces`, so construct them with `Default::default()` or update explicit struct literals.

### Added

- Studio adopts a six-region workspace shell with a vertical workbench rail, context-sensitive tool strip, unified search pill, collapsible lower panel, and drag-resizable browser and inspector docks.
- Dedicated browsers and flat single-object inspectors cover Part, Sketch, Simulation, Assembly, Sheet Metal, Surface, Drawing, CAM, Motion, Render, Inspect, Ergonomics, and Print Preflight workbenches.
- An upper-left viewport display HUD provides quick controls for shading, fit, projection, isometric view, and active mode pills.
- Assistant patches display inline parameter and feature review cards with per-body 3D ghost-diff highlights and shared browser diff badges.
- Simulation workflows display floating 3D callout pills for loads and supports and highlight all coplanar faces on hover.
- Demo Mode adds a `calibr-demo record` CLI alias to compile `.trajectory.json` walkthroughs into videos, step frames, and Markdown guides.

### Changed

- Compact Sketch and Part tool strips collapse secondary tools into a More popover while keeping Finish Sketch and Cancel pinned.
- Offscreen rendering and drawing sheets scale HUD overlays, title blocks, BOM tables, and sheet frames by `dpi_scale` and fit ISO and ANSI aspect ratios symmetrically.
- Simulation colorbar legends dock below the upper-left viewport HUD, and the File menu adds Save As, Import, and Close actions.

### Fixed

- Overlay 3D meshes respect active section planes, apply depth bias against solid faces, and cache GPU buffers across camera navigation.
- Hidden and clipped faces no longer trigger false selection or hover highlights, and Assistant patch previews reject stale document or configuration revisions.
- Sketch status bars report the active plane name and offset, and Assembly viewports fit and label bounds cleanly.

## [0.12.0] - 2026-12-14

### Added

- Simulation studies now support multi-body per-body materials, tie constraints, multi-item supports and loads, thermal convection, topology optimization, contact, bolt preload, and elasto-plastic analyses.
- The Simulation Setup panel now organizes materials, supports, and loads in a unified collapsible tree with separate Setup and Results tabs and a searchable Material Library modal.
- Part modeling adds surface continuity and open offsets, sheet-metal flanges, standard hole wizards, exact B-Rep face and edge measurement, feature renaming, and a Design Table modal for parameters.
- Sketching adds horizontal, vertical, diameter, and driven dimensions, slot primitives, live drag solving, and a sketch-plane grid.
- Assembly, Drawing, CAM, Motion, Render, and Ergonomics workbenches add BOM and mate management, hatching and markers, B-Rep machining feature extraction, live BSDF path-traced rendering, spine flexion controls, and build-volume and thin-wall preflight checks.
- Studio automation adds a unified AXP host with strict capability schemas, lazy state snapshots, and trajectory video export up to 1440p60 AV1.

### Changed

- Simulation, video export, material library, and automation dependencies now require femr 0.6.2, vidr 0.1.3, matlr 0.3, and axp 0.7.0.
- Viewport navigation defaults to right-mouse orbit and middle-mouse pan with consistent zoom and orbit directions.

### Fixed

- Tangential and grazing FEA load glyphs offset cleanly from solid faces instead of penetrating the mesh.
- Sketch-plane grids stay restricted to the Sketch workspace, and modal backdrops block interaction with background panels.
- Assembly overlap detection now probes degenerate topology without false negatives.

## [0.11.0] - 2026-12-11

### Added

- `studio`: Calibr opens to a blank document with the Start Hub, an interactive feature builder panel, and live 2D sketch previews on the canvas. Pick a sample or template from Start Hub to start from an example.
- `window`: The main window sizes itself to the active display, remembers its size, position, and maximized state across mixed-DPI monitors, and enforces minimum sizes so panels do not overlap. No action needed.
- `interface`: Interface Size presets (90%, 100%, 110%, 125%) scale all chrome and text while keeping the 3D viewport crisp. Click the UI percentage chip in the status bar or choose a preset in Settings.
- `modeling`: Fillets and chamfers can select sharp edges directly, profiles support inline hole cutouts, and multi-edge chamfers fall back to vertex-disjoint batches when needed. No action needed.
- `automation`: Live Studio control and semantic UI inspection now run on AXP 0.2 with real DOM bounds and a unified action dispatcher across UI controls, CLI (`calibr-cu action`), and the Assistant. Update external AXP clients to AXP 0.2.

### Changed

- `typography`: Bundled UI and 3D viewport typography now uses Orlo Sans and Orlo Mono with larger minimum text sizes, true Unicode math and unit symbols, and no system font fallback. No action needed.

### Fixed

- `viewer`: 3D picking, gizmo dragging, sketching, zoom-to-cursor, and 2D HUD overlays now use consistent logical coordinates and scale cleanly on HiDPI displays. No action needed.
- `studio`: Toolbar accent icons, sidebar action buttons, tree and status-bar ellipses, platform shortcut labels, and stacked inspector rows now render cleanly without clipping in Dark and Light themes. No action needed.
- `meshing`: Boundary face recovery now splits the longest edge of unpierced obtuse boundary triangles instead of inserting their centroid, preventing sliver cascades during volume meshing. Remesh models that failed with a boundary face recovery error.
- `modeling`: Flush boolean contacts apply a small perturbation fallback, mirrored circle spans are validated, and AXP export paths are confined to safe output directories. Rebuild models that failed on flush contacts.
- `installers`: Desktop packages ship the Orlo Open Font License notice alongside the application license. No action needed.

## [0.10.1] - 2026-12-10

### Fixed

- `viewer`: Calibr Studio no longer crashes at startup on Windows with a `wgpu` validation error. Download 0.10.1 to replace 0.10.0.

## [0.10.0] - 2026-12-10

### Added

- `CAM`: toolpaths are checked for shank and holder collisions on 3-axis, 3+2, and 5-axis moves, and G-code is linted for unsafe rapids, missing spindle start, and missing retracts before you send it to a machine.
- `simulation`: spinning parts can take centrifugal loads, results report whether reaction forces balance the applied loads, and one analysis can mix several materials.
- `modeling`: fillets and chamfers can target the edges a specific feature created, so they keep the right edges when the model changes.
- `drawings`: datum targets stay attached to their geometry and move with the view when the drawing updates.
- `installers`: Linux releases now come as an AppImage that runs on most distributions without installing. Download it from the release page.
- `installers`: every release lists a SHA-256 checksum for each file, and GitHub can confirm the files were built by this repository. Check your download with the commands in the README before installing.
- `installers`: macOS and Windows downloads are signed by the publisher when a signing certificate is available. Files without a signature carry `-unsigned` in the name; see the README for how to open them the first time.
- `simulation`: Static solves can use an incomplete Cholesky (IC(0)) preconditioner, and large modal solves are equilibrated for stiff and soft regions. Pick IC(0) when Jacobi converges slowly.
- `benchmarks`: An end-to-end impeller benchmark covers modelling, meshing, simulation, toolpaths and drawings, and screenshots can render benchmark views. Run `calibr-bench` to reproduce the published numbers.

### Changed

- `collision`: Viewer picking, assembly clearance and interference, and multibody contact now use the shared `cadr` 0.6.5 collision and spatial-index queries. No action needed.
- `simulation`: static, modal, buckling, thermal, orthotropic, thermo-mechanical, nonlinear plasticity, elasto-plastic, contact, multi-body contact, bolt preload, beam and shell, and immersed (finite cell) analyses now run on the femr 0.6 solvers. Contact and bolt preload results now report the real support reaction forces instead of zeros, and beam and shell results report the equilibrium residual in SI units; other results are unchanged. No action needed.

### Fixed

- `installers`: the macOS app and the Windows installer show the Calibr icon, and the Windows installer lists its version in file properties.
- `installers`: Linux downloads run on Ubuntu 22.04 and other distributions of the same age, not only the newest ones. Use the `.deb`, `.tar.gz`, or AppImage on those systems.
- `installers`: the Linux `.deb` package now also suggests the Vulkan drivers Calibr needs for graphics. Nothing to do if your graphics already work.
- `assembly`: clearance between parts whose meshes pass through each other now reads 0. No action needed.
- `meshing`: Volume meshing runs in parallel and removes sliver elements, so meshes are faster to build and give steadier results. Remesh to pick this up.
- `assembly`: Interference checks skip parts that are clearly apart, so large assemblies check much faster. No action needed.
- `modeling`: Closed NURBS curves keep their seam tangent, so features on lofted and revolved bodies no longer break at the seam. Rebuild models that failed this way.

## [0.9.0] - 2026-12-09

### Added

- `sketch`: combine closed sketch regions with Union, Cut, and Intersect from the Sketch ribbon. Regions keep their identity when the sketch changes, so features built on them stay attached.
- `sketch`: type math and units straight into dimension fields, for example `25mm + 1/8in`.
- `3D printing`: holes and threads can get clearance presets for FDM or SLA printers, horizontal holes can use a teardrop shape that prints without supports, and counterbores and countersinks can sit on the far side of a part.
- `modeling`: sweep a profile along a path made of several connected sketches.
- `drawings`: text in exported PDF drawings is now searchable and selectable.
- `import/export`: STEP files keep GD&T attached to the right faces, and STEP and glTF files keep extra metadata from other CAD tools when you save them back out.
- `assembly`: each instance of a part can use its own configuration, isolating a part no longer loses the visibility you set before, and large files open in the background without freezing the app.
- `rendering`: the Render workspace uses your GPU for path tracing and falls back to the CPU on systems that cannot. Turntable videos can be exported as MP4 or MKV in builds with the `video-export` feature.

### Changed

- `build`: building from source needs `cadr` 0.6.4.

## [0.8.0] - 2026-12-09

### Added

- `3D printing`: Print Check in the Inspect workspace highlights floating bodies, disconnected islands, steep overhangs, and holes in the mesh, and one click drops the part onto the build plate.
- `assembly`: mates that conflict and parts that collide are highlighted in red and amber in the viewport, with a reason for each conflicting mate.
- `files`: saving a `.calibr` file can no longer leave a half-written file if the app is interrupted.

### Changed

- `viewport`: orbiting and editing large models is smoother and uses less memory, and undo history is capped at 64 MiB so long sessions stay responsive.
- `sketch`: sketches with many holes and loops build profiles much faster.
- `build`: building from source needs `cadr` 0.6.3. Fillets and chamfers that are too large now say so instead of failing silently.

### Fixed

- `security`: damaged or hostile `.3dm`, `.3mf`, `.FCStd`, `.f3d`, `.f3z`, and STL files are rejected before they can exhaust memory.
- `security`: the AI Assistant only reads and writes inside the folders you allow, rejects malformed tool requests, and treats text from CAD files as data, not instructions.

## [0.7.0] - 2026-12-08

### Added

- `simulation`: stress analysis runs in the background and can be cancelled, shows factor of safety, lets you probe stress at any point in 3D, refines the mesh until results converge, warns about stress singularities, and supports torque and bearing loads. Open Simulation Setup in the Sim workspace.
- `modeling`: the Direct profile lets you push, pull, replace, and imprint faces without a feature history, with one-key shortcuts. Pick Direct from the top bar.
- `design study`: Design Study in the Sim workspace explores parameter ranges, finds the best trade-offs between goals such as weight and stress, and applies the winning design in one click.
- `rendering`: the Render workspace produces photorealistic images with depth of field and glass, coated, and brushed materials, and exports PNG stills and 360-degree turntables.
- `ergonomics`: Ergonomics in Inspect or Sim places human manikins in your design to check reach, sightlines, posture scores (RULA, REBA, NIOSH), balance, and hand clearance.

### Changed

- `build`: building from source needs `cadr` 0.6.2, `femr` 0.4, `solvr` 0.6.2, and `matlr` 0.3.

## [0.6.0] - 2026-12-08

### Added

- `import/export`: open Fusion 360 `.f3d` and `.f3z` files, alongside FreeCAD and Rhino files.
- `web`: calibr can run in the browser.
- `assistant`: the AI Assistant can float or detach into its own window, streams its progress step by step, stores your API keys encrypted, and remembers past sessions. Set up a provider in Assistant Settings.
- `automation`: start `calibr-app --automation` to let local scripts and agents watch and drive the app.
- `assembly`: Explode in the Assembly workspace spreads parts apart automatically or step by step, with a drag handle and a slider.
- `interface`: the feature tree expands per body, and new typography looks sharper in light and dark themes.

### Changed

- `viewport`: zoom-to-fit leaves more margin, the view refits when the Assistant replaces a part, and the Assistant docks on the right by default.

### Fixed

- `assistant`: exports cannot write outside the chosen folder, multi-body exports include every body, and an Assistant edit undoes in one step and rolls back cleanly if it fails.
- `security`: the detached Assistant and automation mode use secure random access tokens, and automation data is only shared when you start with `--automation`.

## [0.5.0] - 2026-12-07

### Added

- `import/export`: read and write IGES, import DXF and SVG sketches, import KiCad circuit boards as 3D boards, and convert STL, OBJ, GLB, and 3MF meshes to STEP or IGES from the command line.
- `modeling`: surface modeling with loft, sweep, boundary, trim, extend, knit, and thicken, plus offset and draft on curved faces and 60-degree helical threads.
- `assistant`: the AI Assistant can review drawings, explain modeling errors, audit models, and take viewport screenshots.
- `interface`: drag 3D handles to push and pull faces live (`Esc` cancels, one `Ctrl+Z` undoes), sketch directly on faces, use context menus that match your selection, and pan with two fingers on a trackpad.
- `interface`: a Start Hub with sample projects and tutorials, a Copilot drawer that previews changes in 3D before you accept them, and one-click 3MF export for slicers.
- `viewport`: smoother edges, dashed hidden lines, and open mesh edges highlighted in magenta.
- `simulation`: thermal and time-based units, rigid-body contact and collision, rubber-like materials, 3D-printed material strength and fatigue, and combined heat and stress analysis.

### Changed

- `drawings`: referenced drawings (XREFs) show in the right place in SVG and DXF exports, and STEP GD&T stays attached to faces after edits.
- `CAM`: 5-axis tilted work planes are written with each controller's native cycles.
- `build`: building from source needs `cadr` 0.6 and `femr` 0.3.

### Fixed

- `import/export`: multi-body STEP and IGES exports include every body, STL to STEP no longer falls back to a bounding box, configuration switching works, and dropping a file on the window opens it.

## [0.4.1] - 2026-12-07

### Added

- `simulation`: plastic deformation and frictionless contact, with faster solver options for large models.
- `CAM`: 3+2 indexed 4- and 5-axis machining with gouge checks.
- `drawings`: referenced drawings reload when their file changes, feature control frames follow ISO and ASME, and STEP export includes GD&T.
- `viewport`: the GPU viewport gains realistic lighting, ambient occlusion, ground shadows, solid section caps, and stress colour maps.
- `interface`: edits, undo, and redo update the model live, simulations run on the GPU, open and save use your system's file dialogs, and export to STEP, STL, DXF, and GLB works from the app.
- `CLI`: `calibr cam` and `calibr accel` commands.

### Changed

- `CLI`: `dfm` and `fea` with a GPU backend now report a missing feature instead of quietly running on the CPU.
- `build`: building from source needs `cadr` 0.5.1 and `femr` 0.2.1.

### Fixed

- `viewport`: 3D labels show every letter and symbol, sit on a dark backdrop, and stay readable over the model; 2D drawings hide lines correctly; status bar text shortens at word boundaries.

## [0.4.0] - 2026-12-06

### Added

- `viewport`: a fast GPU viewport with realistic materials and lighting.
- `interface`: undo and redo, an editable Inspector (`Ctrl+1`), crash recovery, five workspace profiles, a 2D drafting bar, a shape bin for quick parts, and paper-space layout tabs.
- `simulation`: contact with friction, bolt preload, beam and shell elements, plastic deformation, and rigid-body motion studies.
- `CAM`: 2.5D, 5-axis, and lathe toolpaths with gouge checks and G-code output.
- `modeling`: quick primitives (sphere, cone, torus, wedge, prism, 3D text), align and drop-to-plane, drafted, thin, and up-to-face extrudes, tapped holes, tangent-chain fillets, sheet metal unbend and rebend, weldment frames, and engineering calculators. Rebuilds after an edit are faster.
- `assembly`: linked parts, nested STEP assemblies, a standard parts library, and simplified shrinkwrap parts.
- `sketch`: object snaps (`F3`), ortho mode (`F8`), layers, blocks, freehand curves, notes, and multi-leaders.
- `import/export`: SVG import, fuller DXF support, glTF with materials, and a sandboxed macro runner.

### Changed

- `simulation`: static, vibration, and buckling analyses are much faster on large models.
- `viewport`: orbiting no longer rebuilds the model, and picking small items is more accurate.
- `build`: building from source needs `cadr` 0.5 and `numr` 1.1.

### Fixed

- `drawings`: PDF exports include text, lowercase letters and the `±`, `Ø`, and `°` symbols, and arrowheads on linear dimensions.
- `import/export`: STL files with degenerate triangles import with a warning instead of failing.

## [0.3.0] - 2026-12-06

### Added

- `modeling`: datum planes, axes, and points, draft, ribs, helical threads, loft guide curves, sheet metal flanges, hems, and jogs, and face offset and delete.
- `sketch`: ellipses, slots, and polygons, tangent and equal-length constraints on curves, and navigation presets that match other CAD tools.
- `drawings`: multi-page PDF drawings with bills of materials, weld symbols, and surface finish callouts.
- `assembly`: slot, cam, screw, width, and symmetric mates with motion.
- `import/export`: STEP export of extrusions, revolves, and GD&T.

### Changed

- `interface`: a new desktop app with seven workspaces and light and dark themes.
- `simulation`: stress analysis is up to 131 times faster and handles much larger models.

## [0.2.0] - 2026-12-06

### Added

- `modeling`: shell, offset solid, variable-radius fillets, and freeform sweeps and lofts.
- `CLI`: `draw` exports drawings to SVG, DXF, and PDF, `dfm` checks manufacturability, `fea` runs stress analysis, and `mcp` connects AI tools.

### Changed

- `build`: building from source needs `cadr` 0.4.

## [0.1.1] - 2026-12-06

### Added

- `simulation`: stress, vibration, heat, and buckling analysis, topology optimization, manufacturability checks, tolerance stack-ups, and export to Gmsh and CalculiX.
- `assistant`: AI tools can read and edit models, compare versions in 3D, and sync with ECAD tools.

### Changed

- `build`: building from source needs `cadr` 0.3.1.

## [0.1.0] - 2026-12-06

### Added

- First release: parametric modeling, sketching, assemblies, 2D drawings, STEP and mesh import and export, and simulation.

[Unreleased]: https://github.com/ml-rust/calibr/compare/v0.16.0...HEAD
[0.16.0]: https://github.com/ml-rust/calibr/compare/v0.15.0...v0.16.0
[0.15.0]: https://github.com/ml-rust/calibr/compare/v0.14.0...v0.15.0
[0.14.0]: https://github.com/ml-rust/calibr/compare/v0.13.0...v0.14.0
[0.13.0]: https://github.com/ml-rust/calibr/compare/v0.12.0...v0.13.0
[0.12.0]: https://github.com/ml-rust/calibr/compare/v0.11.0...v0.12.0
[0.11.0]: https://github.com/ml-rust/calibr/compare/v0.10.1...v0.11.0
[0.10.1]: https://github.com/ml-rust/calibr/compare/v0.10.0...v0.10.1
[0.10.0]: https://github.com/ml-rust/calibr/compare/v0.9.0...v0.10.0
[0.9.0]: https://github.com/ml-rust/calibr/compare/v0.8.0...v0.9.0
[0.8.0]: https://github.com/ml-rust/calibr/compare/v0.7.0...v0.8.0
[0.7.0]: https://github.com/ml-rust/calibr/compare/v0.6.0...v0.7.0
[0.6.0]: https://github.com/ml-rust/calibr/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/ml-rust/calibr/compare/v0.4.1...v0.5.0
[0.4.1]: https://github.com/ml-rust/calibr/compare/v0.4.0...v0.4.1
[0.4.0]: https://github.com/ml-rust/calibr/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/ml-rust/calibr/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/ml-rust/calibr/compare/v0.1.1...v0.2.0
[0.1.1]: https://github.com/ml-rust/calibr/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/ml-rust/calibr/releases/tag/v0.1.0
