# Plan: split the very long functions in `src/app/mod.rs`

*Written 2026-12-04. Line numbers are from that day (mod.rs = 5,580 lines) and will
drift: use the comment text in the code as the anchor, not the number.*

**Progress: steps 1-12 of section 8 are done (mod.rs is now about 1,335 lines; `fence_window` lives in `src/app/fence_window.rs` as a ~420-line orchestrator with the item loop still inline). Step 4 added `src/app/fence_logic.rs`; step 5 added `src/app/actions.rs` (`process_actions` is a dispatcher; `Layout::move_item` and `drop_items_decision` extracted with tests; `refresh_watched_paths` replaces the 4 identical copies); step 6 added `src/app/tick.rs` (`update_inner` is a list of steps; `typed_command` extracted with a test); step 7 split `page_settings` into free `settings_*` sections plus `apply_settings_outcome` (`SettingsView` / `SettingsOut`); step 8 grouped the five ink maps into `InkCache` (`self.ink`; `clear_decisions` clears only dark/rects/gen, as the old code did); step 9 moved `show_fences` to `src/app/boxes.rs` with tested `desk_revision`, `night_state`, `centre_in_rect` / `box_is_hidden_from_view`, `box_look`, `decide_ink`, `fade_target`, plus `claimed_and_targets`, `show_toasts` (toasts.rs) and `apply_box_cmds`. Skipped: `recover_graphics_if_lost` / `prepare_box_pass` / `sync_box_window` (left inline in `show_fences`), the ink cache-bookkeeping around `decide_ink` (stays inline in the loop), the parts of section 7 item 13 `parse_new_request`, `sync_step`, and `tab_drop_target` (item 5). Steps 10-12 moved `fence_window` to `src/app/fence_window.rs` and extracted pieces A-K, M, N, O1-O6, P, Q as free functions (plain parameters, no `FenceFrame` / `FenceOut` structs: not needed; `GridMetrics` and `PageInfo` are the only new structs), plus the tested pure `fence_logic::tab_drop_target`. Left: step 13 (selection band, headings, the item loop O7-O11, still inline in `fence_window`), optional 14.**

## Summary (for the owner)

`src/app/mod.rs` still has four huge functions: the one that draws a box and reacts to the mouse
(`fence_window`, ~980 lines), the "every frame" function (`update_inner`, ~685), the "do what was
requested" function (`process_actions`, ~410) and the settings page (`page_settings`, ~365). AI
agents edit these badly because one small change means reading a thousand lines and keeping a
dozen temporary values in mind. The plan cuts each into named pieces of about 20–100 lines in
separate files, **without changing behaviour**, one small buildable commit at a time, each followed
by a live check. Before the risky steps, automatic tests are added for the small decision rules
that can be pulled out as plain functions. Honest effort: 10–14 focused sessions; the box-drawing
function is ~40 % of that and the only high-risk part. Recommendation: do steps 1–9 first (5–6
sessions, low risk, most of the benefit), then decide on 10–13.

## 0. Facts that shape the plan

- Child modules (`src/app/x.rs` with `use super::*;`) can read private fields of `DeskApp` and
  `UiState`, so moves need no visibility changes (`menus.rs`, `personalize.rs` already do this).
- `mod.rs` has no tests today; existing tests live in `fence_layout.rs`, `search.rs`, `model.rs`,
  `layout_plan.rs`.
- Two `continue`s inside `process_actions` arms (`DropFiles` into a folder, `DropItems` into a
  folder box) must become `return` when the arms move into methods.
- The `if !showing_full { return; }` inside the `CentralPanel` closure of `fence_window` must stay
  in the orchestrator.

| Function | Lines | Section |
|---|---|---|
| `fence_window` (free fn) | 982 | 1 |
| `update_inner` | 684 | 2 |
| `process_actions` | 410 | 3 |
| `page_settings` | 365 | 5 |
| `show_fences` | 349 | 4 |
| `DeskApp::new` | 232 | optional, last |

## 1. `fence_window`

Shared structs, created first:

```rust
/// Read-mostly values worked out once per box frame and handed to every piece.
struct FenceFrame<'a> {
    ctx: &'a egui::Context, desk: &'a DeskState<'a>, ppp: f32,
    showing_full: bool, pointer_inside: bool, any_down: bool,
    ole_hover: Option<Pos2>, hovering_files: bool, expand_on_hover: bool,
    rect: Rect, current: Rect, areas: FenceAreas, tabs_data: Arc<TabsData>, sel: usize,
}
/// What the frame reports back (the old (bool, bool) plus the folder under OLE files).
#[derive(Default)]
struct FenceOut { dirty: bool, wake: bool, drop_folder: Option<Spot> }
```

`fence`, `st`, `icons`, `actions` stay separate `&mut` parameters (never stored in a struct).

Pieces in call order (landmark comment → helper):

| # | Landmark | Helper |
|---|---|---|
| A | debug logging (flags 0, 3) | `log_frame_debug` |
| B | "Hover-to-open for rolled-up boxes", `hot_boxes` | `update_hover_open -> (pointer_inside, any_down, showing_full)` |
| C | `hover_at`, focus, `sizes`/`burst` (delete dead `want` lines) | `track_focus_and_size` |
| D | "Remember where the person moved or resized the box" | `remember_box_rect -> dirty` |
| E | "Files dragged in from another program…" | `take_ole_drops -> wake`, then `ole_hover` |
| F | `CentralPanel` start: current rect, picture, glass/no-glass paint, outline | `current_box_rect`, `paint_box_background` |
| G | "Safety net: an icon drag whose end was never reported", drag-over hints | `clear_stale_icon_drag`, `paint_landing_outline` |
| H | "Background: right-click menu for the box" | `box_background_click` |
| I | "The tabs are rebuilt only when…" | `tabs_for -> Arc<TabsData>` |
| J | "Title: drag to move…" | `title_bar` |
| K | "Renaming box or tab." | `rename_box_or_tab -> dirty` |
| L | `if !showing_full { return; }` | stays in orchestrator |
| M | "Tabs." | `tabs_strip` (+ pure `tab_drop_target`, `paint_tab_insert_marker`) |
| N | "Widget content." | `widget_content` (gets `&mut WidgetConfig` + id, not `fence`) |
| O1 | Ctrl + wheel icon size | `ctrl_wheel_zoom` (+ pure `next_icon_size`) |
| O2 | metrics (details, cell, group, style, icon, manual, paged) | `GridMetrics` via `grid_metrics` |
| O3 | folder box Back row | `back_row` (+ pure `back_target`) |
| O4 | Details column header | `details_header_row` |
| O5 | paged block, dots | `paging -> PageInfo` (+ pure `page_metrics`, `wheel_page_step`) |
| O6 | ScrollArea setup | `scroll_area_for` |
| O7 | selection band, `grid_order` cache | `band_interaction` |
| O8 | group headings | `paint_headings` |
| O9 | the item loop | see below |
| O10 | `drag_into`, drop on empty space → end, band paint, reorder | `finish_item_pass` (+ pure `apply_reorder`, `move_to_end`) |
| O11 | empty-box message | `empty_message` |
| P | "Resize grips" | `resize_grips` (+ pure `resized_size`) |
| Q | "Files from another program over this box: tell the drop…" | `report_drop_target` |

The new `fence_window` is ~130 lines and still returns `(dirty, wake)`, so `show_fences` does not
change.

**The item loop (O9, ~220 lines, the hard part).** Two structs: `GridCtx` (read-only: items,
item_keys, lay, grid_min, clip, dcols, style, icon, details, manual, group_runs, own_drag,
band_rect, ole_hover, sel) and `GridAcc` (written: reorder, drag_found, dropped_into,
item_rects). Per-item helpers, **in this exact order, never reordered**: `scroll_to_item` (scroll
first, then the off-screen skip), `drop_hint_over_item`, `band_select`, `paint_one_item`,
`click_select` (pure `apply_click`), `item_drag_start_and_badge`, `drag_out_to_other_program`,
`item_drop` (pure `drop_op_from_modifiers`), `item_double_click`, `item_manual_reorder`,
`item_prepare_menu_and_rightclick`, `item_hover_tip` (last: it consumes `resp`). All of it stays in
one file (`fence_items.rs`): it remains the only copy of click/select/drag/drop/rename/menu code.

Borrow notes: helpers inside the `CentralPanel` closure take reborrowed `&mut` params; build
`GridCtx`/`GridAcc` inside the `area.show` closure; `tabs` borrows from the `Arc<TabsData>`, never
through `fence`; keep the `wc = fence.widget.as_mut()` if/else in the orchestrator.

Files: `src/app/fence_window.rs` (~650: structs, orchestrator, A–N, P, Q), `src/app/fence_items.rs`
(~650: O1–O11, item helpers, `drop_spot`, `drop_op_code`, `rename_in_place`), and
`src/app/fence_logic.rs` (~250, no egui, pure functions + tests).

## 2. `update_inner` → `src/app/tick.rs`

Already a chain of comment-headed blocks; each becomes a `&mut self` method, called in the same
order (**never reorder**): `check_pause_state`, `drain_scan_results -> changed_files`,
`desktop_typing` (+ pure `typed_command(mods, vk, mode)` table), `apply_desktop_menu_setting`,
`warm_up_menu_helper`, `schedule_update_check`, `check_onedrive_sync` (+ pure `sync_step`),
`take_picked_layout`, `handle_new_box_requests` (+ pure `parse_new_request`), `cfg_fp` inline →
`cfg_changed`, `handle_box_shortcuts`, `follow_virtual_desktop`, `update_pages` (+ pure
`next_page`, `page_count`), `handle_hide_hotkey`, `handle_search_hotkey`, `update_icon_sizes`,
`refresh_colours -> colour_changed` (keep the `font_names = "\0restyle"` sentinel exactly),
`update_fonts`, `poll_icons_and_sweep`, `handle_tray_commands`, `handle_display_changes`, (boxes /
settings / Personalize calls stay inline), `handle_shell_menu_results`, `drain_background_inboxes`,
actions pass inline, `save_if_settled`. Shared locals: only `changed_files`, `cfg_changed`,
`colour_changed`, `ids_before`, `had_actions`. Put `#[cfg(windows)]` on whole methods (with a no-op
twin), never on half a body. `update_inner` ends at ~60 lines; `tick.rs` ~750.

## 3. `process_actions` → `src/app/actions.rs`

A ~50-line dispatcher `match a { Act::X{..} => self.act_x(..), … }` with methods per arm group:
`act_move_item` (pure part into `Layout::move_item` in model.rs, tested), `act_drag_out`,
`act_drop_files` (**continue → return**), `act_move_to_new_box`, `act_new_box`, `act_new_widget`,
`act_delete_box`, `act_restore_deleted`, `act_export_layout`, `act_import_layout`,
`act_drop_items` (**continue → return**; pure `drop_items_decision` with its five branches tested
first), `act_restore_backup`, `act_item_menu`, `act_prepare_menu`, `act_browse`, `act_recycle`,
`act_open_with`, `act_new_folder_box`, `act_set_box_hotkey`, `act_apply_look_to_all`; one-liners
inline. Keep `std::mem::take(&mut self.actions)` at the top. In `DropFiles`, collect new `Act`s in
a local Vec, then extend `self.actions`. Separate commit: one `refresh_watched_paths` helper for
the 4 copies of "refresh extra_paths + scan_wake.send". ~480 lines.

## 4. `show_fences` → `src/app/boxes.rs` (+ `toasts.rs`)

Helpers: `claimed_and_targets`, pure `desk_revision`, `recover_graphics_if_lost`,
`prepare_box_pass` (+ pure `night_state`), per-box loop pieces `box_is_hidden_from_view` (pure
`centre_in_rect`), pure `box_look(fence, settings, ink_dark)`, **pure `decide_ink`** (hysteresis on
at > 0.60, off at 0.50, night `under_tint`), pure `fade_target`, `sync_box_window`; then
`show_panels`, `show_toasts`, `apply_box_cmds`.

Main risk: the loop holds `hosts`, iterates `self.layout.fences.iter_mut()` and mutates many other
`self` fields at once; it compiles only because they are disjoint fields. Rule: **no helper in this
loop takes `&self` / `&mut self`**; pass fields. First, as its own mechanical commit, group the
five `ink_*` maps into `struct InkCache { dark, rects, gen, pic, night }` (`self.ink.dark`…).
`box_look` takes `&Settings` and `&Fence`, not `&Layout`.

## 5. Settings → `src/app/settings_pages.rs`

`page_settings` becomes nine free section functions taking `(ui, s: &mut Settings, view:
&SettingsView, out: &mut SettingsOut)`: general, desktop, monitors, auto tabs, computer, sync
(`self.sync_seen = None` → `out.reset_sync_seen`), updates, saved layouts, then
`apply_settings_outcome(&mut self, out)` keeping today's order (dirty, icons, shortcut-ext,
monitors, forget-setup, broken-shortcuts). Also move `show_manager`, `manager_contents`,
`page_boxes`, `page_layout`, `broken_shortcuts_section`, `rules_editor` (~1,000 lines total).

## 6. Other clean moves

| New file | Contents | ~Lines |
|---|---|---|
| `toasts.rs` | four toast functions + toast block | 200 |
| `style.rs` | `setup_style`, `refresh_accent`, accent, `make_tray`, `TrayCmd`, icons | 280 |
| `search_ui.rs` | `show_search`, `search_widget`, `recent_widget`, `type_ahead`, `SearchState` | 400 |
| `rename.rs` | `finish_rename`, `show_rename`, `rename_in_place`, `rename_new_when_shown`, `start_rename` | 230 |
| `file_actions.rs` | paste, delete, create new, selected paths, item homes, undo | 270 |

Result: `mod.rs` ~1,300 lines (types, `UiState`, `DeskApp`, `new`, `update`, small helpers).

## 7. Tests to add first (write them against today's code, before moving it)

1. `drop_op_from_modifiers(alt, ctrl, shift)`: Alt or Ctrl+Shift → 3, Ctrl → 2, Shift → 1, else 0.
2. `apply_click`: plain click selects one; Ctrl toggles.
3. `next_icon_size` + wheel accumulator (16/128 limits, fractional touchpad notches).
4. `page_metrics`, `wheel_page_step` (±30 thresholds).
5. `tab_drop_target` (rule tabs stay in the rules part; Folders/Other stay last).
6. `apply_reorder`, `move_to_end` (case-insensitive paths; from == to is a no-op).
7. `back_target(root, now)`.
8. remember-rect rule (rolled-up boxes keep stored height; 0.5 threshold; width > 10).
9. `resized_size` (grip bits, minimum 120×60).
10. `decide_ink`, `fade_target`, `box_look`, `centre_in_rect`.
11. `drop_items_decision` (5 branches), `Layout::move_item`.
12. `typed_command` (the whole desktop-typing shortcut table).
13. `next_page`, `page_count`, `parse_new_request`, `sync_step`, `desk_revision`.

Optional (one time-boxed session): a headless egui test harness for `fence_window`
(`egui::Context::default()`, `IconCache::new`, `UiState::default()`, fake `DeskState` with 5
items; feed pointer events; assert on selection, actions, tab, rect). Unverified whether
`droptarget`/`ghost` tolerate no window; if it can't run, skip it.

Only a live check covers: real mouse drags (≥150 ms waits), drag to/from Explorer (OLE), ghost
image, F2 rename focus, Windows right-click menu, type-to-jump, resize grips, roll-up, glass,
widgets, pages, virtual desktops, monitor changes, idle CPU.

## 8. Order of work (one buildable commit each; back up layout.json first)

| # | Step | Live check after | Risk |
|---|---|---|---|
| 0 | Baseline CPU/RAM; write the checklist below | – | none |
| 1 | `toasts.rs`, `style.rs`, `rename.rs`, `file_actions.rs` (pure moves) | toasts, tray, F2, paste/delete | low |
| 2 | `search_ui.rs` | search hotkey, search & Recent widgets, type-to-jump | low |
| 3 | `settings_pages.rs` (move only) | Settings pages, rules editor | low |
| 4 | Tests for pure rules (section 7), in the old locations first | smoke | low |
| 5 | `process_actions` split, then `refresh_watched_paths` | drops from Explorer (box, folder icon, folder box, Recycle Bin), drag between boxes, delete/undo box, new box/widget/folder box, backups, export/import | low–medium |
| 6 | `update_inner` → `tick.rs` (`typed_command` test first) | desktop typing keys, Ctrl+Alt+F2..F10, pages, hide/show, Ctrl+Alt+B, OneDrive sync, monitor replug, Win+D | low–medium |
| 7 | Settings sections (`SettingsView`/`SettingsOut`) | every setting once, sync, restore, monitor mode, updates | medium |
| 8 | `InkCache` grouping (rename only) | adaptive text, wallpaper tint | low |
| 9 | `show_fences` → `boxes.rs` + pure helpers with tests | glass, fade, night look, shadow, full-screen pause, pages, sleep/resume, idle CPU | medium |
| 10 | `fence_window` 1: structs, A–E, Q | hover-to-open, move/resize persistence, OLE cursors | medium |
| 11 | `fence_window` 2: F–K, M | title drag/snap, roll-up, right-clicks, renames, tab reorder, picture | medium |
| 12 | `fence_window` 3: N, O1–O6, P | widgets, grips, Ctrl+wheel, paged box, details header, Back row | medium |
| 13 | `fence_window` 4: O7–O11 in 3 sub-commits (band/headings/post-loop; paint/click/double-click/tip/menu; drag/drop/reorder) | **full checklist every time** | **high** |
| 14 | optional: `DeskApp::new`, `page_layout` | startup, first run | low–medium |

**Live checklist (~10 min):** click, Ctrl+click, click empty clears, rubber band (with/without Ctrl,
across group headings, in Details rows); drag between boxes (outline, onto folder icon, Ctrl copy /
Shift move / Alt shortcut, onto a program, Recycle Bin, auto-sort box, bare desktop); drag out to
Explorer and in from Explorer (7-Zip, multi-file badge, ghost); manual reorder and drop on empty
space; F2 rename in icons and Details (Enter, Esc, click away); right-click icon / empty / title /
tab; type-to-jump and scroll into view (also in a paged box); tabs click and reorder; three resize
grips, roll-up, hover-to-open; pages and dots; widgets; Details sort; group headings (type, date,
name, size); folder box Back row; idle CPU ~0 % after a minute.

## 9. Rules for agents doing this work

- Behaviour-preserving only: no renames of saved fields, no features, no reordering of statements
  touching egui input or `st` / `actions`.
- One step per commit; run that step's live check before committing; if a check fails, revert the
  step rather than patch forward.
- Update the CLAUDE.md "Where to start" pointers, docs/ARCHITECTURE.md and docs/STATUS.md as each
  step lands.
- The item loop stays the only copy of click/select/drag/drop/rename/menu code (`fence_items.rs`).
