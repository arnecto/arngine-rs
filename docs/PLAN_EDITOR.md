# Plan: a modern look and workflow for the scene editor

Status: design chosen by the owner on 2026-12-22 from HTML mockups; plan not started. No engine code was changed. Sizes are estimates. Claims marked **(not verified)** were not read or run.

## 1. What was chosen

One editor with **two panel layouts, switched in Settings** and remembered between runs:

- **Docked** (default): toolbar on top, Outliner left, Inspector right, status bar at the bottom.
- **Floating**: the 3D view fills the window; Outliner and Inspector are translucent cards over it, the tools sit in a bar at the bottom centre.

Three themes, also in Settings: **Graphite** (default; dark, blue accent), **Slate** (blue-grey, orange accent), **Light**. `H` hides the whole UI in either layout.

```
Docked                                     Floating
+----------------------------------------+ +----------------------------------------+
| file undo redo | tools | Add | Play  * | |[file]                      [Inspector] |
+----------+-----------------+-----------+ |[Outliner]                  [         ] |
| Outliner |                 | Inspector | |                                        |
|          |     3D view     |           | |               3D view                  |
+----------+-----------------+-----------+ |                                        |
| mode, selection      keys  car data fps| |      [tools Add undo Play * Hide]      |
+----------------------------------------+ +----------------------------------------+
  * = Settings
```

## 2. The editor today

Seen in the window on 2026-12-22 (build of `feature/car-crossover`, scene `test-two-idle`): two fixed 190-point panels in the default egui look; a column of 12 to 15 equal text buttons (play, restore, default, undo, redo, 2 car and 6 obstacle add buttons, delete) above the object list; scene file and car data below it; properties and sun on the right. No icons, grouping, search, gizmo, status bar or settings. Mode and selection are shown only in the window title.

## 3. Design

### 3.1 Toolbar, lists and inspector

- **Toolbar:** scene name with an unsaved dot, Open, Save; Undo, Redo; Select, Move, Rotate; **Add** menu (Sedan, Crossover, then the six obstacles; entries disabled at the limits, with the reason on hover); Play (green) and Restore layout; Settings. "Default scene" moves into the scene (Open) menu.
- **Outliner:** search field; groups Cars (n / 4), Obstacles (n / 32), Environment (Sun); an icon per type; a "driven" tag on the driven car. Delete is in the Inspector header, in a right-click menu and on `Del`.
- **Inspector:** header with name, Focus (`C`) and Delete; collapsible sections. Car: Transform (X, Y, Z with coloured labels; yaw, pitch, roll), Vehicle (type, "Drive this car"), Launch (speed, direction, spin). Obstacle: Transform (position; a yaw field is new, today only keys turn it). Sun selected or nothing selected: sun sliders, reset, one "Car data" line per car type.
- **Status bar:** mode and selection (the same text as the window title, which stays), key hints for the current mode, car data result, frame rate. In the floating layout only errors appear, as a small card.
- **Play mode:** all panels hidden as today, plus a small "Stop (E)" chip and a green frame.

### 3.2 Viewport

- **Gizmo** on the selected object: Move (three axes; the existing free drag on the ground stays) and Rotate (yaw for every object; pitch and roll for cars). Drawn over the scene with the egui painter, so it is never hidden by geometry. One drag is one undo step, with the limits of the other edits.
- **Snap** toggle: 0.25 m and 15 degrees, the steps the keys use today.
- Selection highlight stays as the renderer draws it. No orientation widget in the first version.

### 3.3 Keys

Existing keys do not change. The mockups showed `W`/`E` for the gizmo tools and `Esc` for Stop; **these clash with the current controls** (`W` flies the camera, `E` leaves edit mode, `Esc` closes the program), so:

| Key | Action |
|---|---|
| `1` / `2` / `3` | Select / Move / Rotate tool (new) |
| `H` | Hide or show the editor UI (new, edit mode) |
| `E` | Leave the editor, or stop playing (unchanged) |

`1`, `2`, `3` and `H` are unused today, the sound binding (`M`) included. An Unreal-like scheme (`W` `E` `R` tools, flying only while the right button is held) is possible later; it changes habits, so it needs the owner's word.

### 3.4 Settings file

`editor_settings.json` next to `scenes/` (ignored by git): `{ "version": 1, "layout": "docked" | "float", "theme": "graphite" | "slate" | "light", "snap": false }`. Written when a setting changes (temporary file and rename, as scene files are), read at start. A missing file means defaults; a broken one logs one error line and means defaults. Not part of undo, scenes or hashes.

### 3.5 Window size

The window opens at 1280 x 720. Docked panels take about 540 points, which is too much at a 150 % display scale (853 points wide). So docked panels are resizable (200 to 360 points), both layouts scroll inside the cards, and the toolbar wraps. Floating cards can be collapsed to their title.

## 4. What egui can do, and what would need a crate

### 4.1 No new crate (the recommendation for every step)

egui 0.38.1, already in the tree: side, top and bottom panels (resizable), floating windows or areas with translucent frames, menus, collapsing headers, search field, custom colours and spacing for the themes, a painter for icons and the gizmo, hover texts. `serde_json` covers the settings file. Exact names of the 0.38 style and window APIs must be read from the crate source by the implementing agent.

- **Icons:** about 20 line icons drawn with the painter (`icons.rs`).
- **Gizmo:** own code. The math (project the axes, hit test on screen, closest point of the mouse ray on an axis, angle in the ring's plane) is headless and testable in `editor.rs`.
- Real blur behind the floating cards is not available without an extra render pass; the cards are only translucent.

### 4.2 Optional crates (each needs the owner's approval and a decision-log row)

| Crate | Would give | egui match | Verdict |
|---|---|---|---|
| `egui-phosphor` 0.15.0 | a large icon font instead of own drawings | requires egui 0.38 (read in its manifest) | optional; worth it if the own icons look poor |
| `egui_dock` 0.23.0 | panels dragged, tabbed and re-docked | release for egui 0.38 (web search; manifest **not verified**) | not needed: the two layouts cover the request |
| `transform-gizmo-egui` 0.11.0 | ready move, rotate and scale gizmo | **requires egui 0.36** (read in its manifest): does not fit 0.38.1 | not usable now |

## 5. What other editors do (study)

- **Unreal:** toolbar with play controls, Outliner, Details panel, temporary content drawer; `W` move, `E` rotate, `R` scale, `Q` hides the gizmo ([interface](https://dev.epicgames.com/documentation/en-us/unreal-engine/unreal-editor-interface), [transforming actors](https://dev.epicgames.com/documentation/en-us/unreal-engine/transforming-actors-in-unreal-engine)).
- **Godot:** Scene dock, Inspector dock, viewport in the middle with its own toolbar ([first look](https://docs.godotengine.org/en/stable/getting_started/introduction/first_look_at_the_editor.html)).
- **Unity:** Hierarchy, Scene view with gizmos, Inspector ([editor interface](https://docs.unity3d.com/Manual/unity-editor.html)).
- **Blender:** 3D viewport with Outliner over Properties on the right ([workspaces](https://docs.blender.org/manual/en/3.5/interface/window_system/workspaces.html)).

Shortcuts, gizmo details and play-mode tint of Godot, Unity and Blender were **not verified** in their docs (the pages did not load). Nothing in this plan depends on them.

## 6. Prerequisite and order

**Nothing starts until `feature/car-crossover` is in `main`.** It changes `editor.rs`, `editor_ui.rs`, `window.rs`, `car.rs` and `car_renderer.rs`; this design was checked against it as of `1c550a2` (several cars, type, launch per car, "Drive this car", car data per type). The approved optimization plan waits for the same merge; its measuring step and the editor steps that touch `window.rs` or `car_renderer.rs` should run one after the other, not at the same time.

## 7. Steps

All steps go to Sonnet coder agents (`standard-worker`); the main session reviews, runs and shows each result. Each ends with `cargo fmt --check`, clippy `-D warnings`, release tests, the three headless hashes unchanged, a window smoke test (resize, minimize, close), a journal entry and one commit.

| # | Step | Files (in `crates/engine/src` at the time; the car files are in `crates/cars/src` now) | Size | The owner sees |
|---|---|---|---|---|
| E0 | Split `editor_ui.rs` into `editor_ui/` (`mod`, `outliner`, `inspector`); no visible change | `editor_ui*` | about 500, mostly moved | nothing |
| E1 | Graphite theme, icons, new Inspector look (sections, coloured X Y Z, segmented choices) | `editor_ui/theme.rs`, `icons.rs`, `inspector.rs`, `ui_layer.rs` | about 450 | a modern inspector |
| E2 | Docked layout: toolbar, Add menu, Outliner with search and groups, status bar, resizable panels | `editor_ui/toolbar.rs`, `outliner.rs`, `status.rs`, `window.rs` (frame rate) | about 500 | the new docked editor |
| E3 | Settings menu and file, three themes, `H` | `editor_settings.rs` (new), `editor_ui/settings.rs`, `window.rs`, `.gitignore` | about 300 | theme switch that is remembered |
| E4 | Floating layout | `editor_ui/floating.rs`, `mod.rs` | about 250 | both layouts |
| E5 | "Stop (E)" chip and frame in play mode (the UI must take the mouse over the chip only) | `editor_ui/`, `window.rs` | about 150 | clear play mode |
| E6 | Move gizmo, tools `1` `2` `3`, snap | `editor.rs`, `editor_ui/gizmo.rs`, `window.rs`, `car_renderer.rs` (camera matrix) | about 500 | move along an axis, up and down too |
| E7 | Rotate gizmo, obstacle yaw field | `editor.rs`, `editor_ui/gizmo.rs`, `inspector.rs` | about 350 | turn with the mouse |
| E8 | Open menu with the list of scenes, Default scene in it | `scene_file.rs`, `editor_ui/toolbar.rs` | about 150 | no typing of names |

About 3,000 new or changed lines **(estimate)**. E1 to E5 are one series of looks; E6 and E7 can be taken earlier if the gizmo matters more (they need only E0).

Acceptance checks beyond the common ones:

- The test "showing the panels without input changes nothing" covers both layouts and three window sizes (853 x 480, 1280 x 720, 1920 x 1080 points).
- Input taken by a card, menu or gizmo never reaches the game or the camera; releases always do (today's rule).
- Gizmo: tests for axis hit, axis drag and ring angle, clamping to the area and ground, one undo step per drag.
- Settings: round trip, missing file, broken file.
- The spec (`EXPERIMENT.md` 3.12, editor bullets) is updated with each visible step.

## 8. Open points

- `1` `2` `3` for the tools (above) or the Unreal-like scheme with `W` `E` `R`.
- `egui-phosphor` or own icons: decide after seeing E1.
- Dragging the floating cards to other places: not planned; egui windows can do it, keeping the positions would add to the settings file.
