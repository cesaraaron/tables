# Fork notes (local only — not committed)

Fork: `cesaraaron/tables` from `taylorotwell/tables`, cloned to `~/src/tables`,
branch `feat/settings-and-workbooks`. Remotes: `origin`=fork, `upstream`=taylorotwell/tables.

Note: `gh repo fork taylorotwell/tables --clone --remote` fails on this `gh`
("--remote flag is unsupported when a repository argument is provided");
`gh repo fork taylorotwell/tables --clone` gives the same result
(origin=fork, upstream=upstream).

## Phase 0 baseline (2026-12-25, unmodified upstream main @ 48d81e6)

- `cargo test --locked`: 60 passed, 0 failed.
- `scripts/mac-app.sh`: builds `dist/Tables.app`, `du -sh` = 43M.
- Stripped binary (`dist/Tables.app/Contents/MacOS/Tables`): 42,803,296 bytes.
- Unstripped `target/release/tables`: 54,967,648 bytes.
- Installed `/Applications/Tables.app` is the same size (41M binary) — untouched; this
  fork is NOT installed (per owner: implement, don't install).
- Cold-launch timing / idle memory: not measured (no GUI launch of the dist build
  was done during baseline). Measure before any future install by launching
  `dist/Tables.app` vs the installed 0.2.0.
- Prefs/data file (same bundle id `app.tables`, so a future install carries data over):
  `~/Library/Application Support/app.tables/prefs.json` — back this up before installing.

## Rune APIs verified at pinned rev 22b484a (in ~/.cargo/git/checkouts/rune-*/22b484a)

- `Tx::set_color_scheme(ColorScheme)`, `AppHandle::set_color_scheme`, `App::color_scheme(...)`
  builder, `tx.color_motion(Spring)` (`rune::tok::motion::CALM`) — all exist.
- `SharedWindowSpec` + `Tx::open_shared_window(spec) -> WindowHandle` exist; secondary
  window shares `App` state, own view fn. `WindowHandle::{raise,focus,close,is_closed}` exist.
  `WindowOptions::default().resizable(false).min_size(..).max_size(..)` via `.options(..)`.
- `App::on_open_files(fn(&mut S, &[PathBuf], &mut Tx))` exists.
- `Cx` has only `system_dark()` (OS value); no resolved-dark accessor, so the app maps
  its `Appearance` itself (plan fallback) and also calls `set_color_scheme` so
  NSWindow/menus/titlebar follow.
- `rune::task::spawn(name, work)` exists (returns io::Result).
- `Tx::announce(msg, LiveRegion)` exists (already used in `actions::export`).

## Implementation results (Phases 1–3, branch feat/settings-and-workbooks)

- Phase 1: `RELEASES` now points at `cesaraaron/tables`. Verified: `/releases/latest`
  on the empty fork redirects to the releases list (no tag), so the daily check
  errors quietly in the background (manual "Check for Updates…" shows the existing
  couldn't-check dialog). Even if the fork later publishes releases, self-install
  still cannot replace this build: `fetch()` requires upstream's Developer ID
  signature (`SIGNED` in update.rs). Bundle id kept as `app.tables`.
- Phase 2: Settings is a real secondary window (`SharedWindowSpec`, shared `App`
  state, no modal fallback needed), ⌘, menu item right after About, segmented
  System/Light/Dark, Esc/⌘W close, single instance via stored `WindowHandle`.
  Appearance persists in prefs under `"appearance"`; applied before first frame via
  `App::color_scheme(initial)` in `build()` plus tx/handle `set_color_scheme`.
- Phase 3: calamine 0.41 behind default-on `workbooks` feature (native only;
  `cargo check --target wasm32-unknown-unknown` passes, calamine absent there).
  `engine::workbook::read/read_imported` converts each visible worksheet to a
  table (`Book – Sheet`); formulas carry over only when they parse, use known
  functions and no other-sheet refs (ODS `of:` syntax normalized), else the
  cached value is used. Parsing runs on a Rune task off the main thread; sheets
  are built from plain cells on the UI thread (Sheet holds Rcs, cannot be sent).
  Finder/Dock/cold launch go through `App::on_open_files` → `open_path`.
  `mac-app.sh` declares the document types as Viewer/Alternate (+UTI for xlsb);
  plist lints clean. No writer; export stays CSV. Decision A implemented; B not.
- Size: without profile changes the fork added 1,024,048 bytes (42,803,296 →
  43,827,344) — over a strict decimal 1 MB, under 1 MiB. Kept `[profile.release]
  lto="thin", strip=true`: 43,386,640 bytes (+583,344 over baseline), 14 min
  release build (no profile ~6 min; fat LTO 32,828,048 bytes but 24 min, rejected).
- Tests: `cargo test --locked` 73 passed (60 upstream + 13 new); clippy
  `--all-targets -D warnings` clean; rustfmt clean. Fixtures in tests/fixtures/
  (xlsx/xls/ods via openpyxl/xlwt/odfpy with cached values patched in; xlsb is a
  hand-written minimal BIFF12 workbook) each < 6 KB (plan said <20 KB ✓), same
  two-sheet contents asserted identical in `engine::workbook::tests`.
- 50k-row check (generated 960 KB xlsx, 150,003 cells, release): parse 201 ms
  off-thread, sheet build 533 ms on UI thread. Not committed (temp file only).
- Installed 2026-12-25 (owner request): upstream 0.2.0 moved to
  `~/Desktop/Tables-0.2.0-upstream.app` (rollback), prefs backed up to
  `~/Desktop/app.tables-prefs-backup-20261225-222719.json` before the swap,
  fork `dist/Tables.app` ditto'd to `/Applications/Tables.app`, `lsregister -f`
  run, dist copy unregistered so LaunchServices has one canonical Tables.
  Launched and verified running (single registration, plist/codesign OK,
  document types claim xlsx/xlsm/xlsb/xls/ods/csv/tsv as Alternate).
- Not verified: GUI launch of the dist build, Settings window visuals, Finder
  Open With registration (needs install + lsregister), cold-launch timing vs
  baseline. Headless runtime tests cover command/appearance/import logic.

## Round 2 (mockup reviewed in Rex pane first, then implemented)

- CSV: separator sniffing (comma default, semicolon locales), Windows-1252
  decode fallback, uppercase .CSV fix. Excel-style fixtures sample.csv /
  sample-ansi.csv. Commit 9cabe7c.
- Sidebar grouping (Variant A): group header per source file (stem), sheets
  indented behind a guide line, foldable (session state), group positioned by
  its latest-edited sheet. Group stored on Doc + Saved (serde default None);
  pre-grouping imports adopt a shared "Book – Sheet" title prefix on load.
- Dirty dot: grouped sheets compare against a runtime snapshot (import or last
  explicit save); dot on sheet + group header; ⌘S (explicit_save) flushes
  Tables storage and re-snapshots the open sheet's group. Source .xlsx is
  NEVER written (Option 2 chosen over write-back). Snapshot is not persisted:
  after relaunch imported sheets start clean.
- Keys: ⌘S Save (menu), ⌘/ sidebar alias, ⌘⇧$/%/# formats (menu shortcuts),
  ⌘; today, ⌘⇧; timestamp, ⌘' copy-above (refs shift), ⌘T insert total (menu).
  81 tests pass. Commit 119a372.
- Still unverified visually: sidebar grouping/dot rendering in the real GUI
  (headless tests assert structure: group-dirty keys, collapse hides rows).

## Round 3 (mockups in Rex pane reviewed first, then implemented)

- REMOVED the dirty dot + ⌘S save (commit 06ff388): snapshots, dirty(),
  explicit_save, File>Save and the Cmd-S key are gone; imported tables
  autosave in Tables like any other. Grouping + other Excel keys kept.
- Sidebar multi-select: App {selected_tables, table_anchor, table_cursor},
  sidebar_slots()/visible_table_ids() shared by UI and keyboard nav.
  Cmd-click toggle / Shift-click range via Tx::mods() in entry on_press;
  Cmd-Up/Down next/prev table (steals grid jump up/down), Shift-Cmd extends;
  Backspace/Delete deletes selection to Recently Deleted when selection
  non-empty (else clears cells); Esc clears; Cmd-A contextual (all visible
  tables while selecting). Checks + tint on rows, "n of m" on group headers,
  selection pill (Delete/Done) in footer, right-click "Delete N Tables".
  Recently Deleted excluded. 81 tests pass.

## Round 4 (mockups in Rex pane reviewed first, then implemented)

- Find (Cmd-F): floating bar anchored under new toolbar SEARCH button
  (Popover::Find), query field + count + prev/next + Match case / Whole cell
  chips + Values/Formulas chips. Matches computed by App::refind (stored,
  refreshed from poll when query changes, on option toggles, change_at and
  undo); highlighted in grid::marks boxed overlays. Cmd-G/Cmd-Shift-G and
  Enter/Shift-Enter in field step w/ wrap + grid::reveal. Current sheet only,
  no replace, no wildcards (decisions from mockup). Gotchas fixed: field key
  "find-field" vs button key "find" (focus collision); App::select clears
  popover so find_step preserves/restores it + re-arms focus via poll
  (focus_when_shown is dropped by the triggering keypress). Commit 9d6d525.
  82 tests pass.

## Round 5 (zoom, sidebar persistence, default handler)

- Zoom: Cx::zoom from App.zoom; stops 25%..400%; Cmd-+/=, Cmd--, Cmd-0;
  View menu items; % button in formula bar resets. Persisted as percent int
  in prefs "zoom" (loader divides by 100 — bug caught by relaunch test).
- Sidebar shown/hidden persisted in prefs "sidebar" ("1"/"0"), written from
  poll when the flag diverges, so every way of toggling it is remembered.
- Handler rank Alternate -> Default for all six document types in mac-app.sh.
  On this Mac all seven types (xlsx/xlsm/xlsb/xls/ods/csv/tsv) now resolve to
  Tables: NSWorkspace.setDefaultApplication took csv/tsv; the Default rank +
  lsregister took the Excel-owned UTIs (verified with duti -x per extension
  and by `open file.xlsx` cold-launching the installed app and importing it).
  Note Swift urlForApplication(toOpen:) still reports Excel for owned UTIs —
  role-mask semantics; duti/Finder resolution is what double-click uses.
- Reinstalled over the running app 2026-12-25: prefs backed up again
  (~/Desktop/app.tables-prefs-backup-20261225-223557.json), previous build in
  ~/.Trash/Tables-prev-20261225-223557.app. 84 tests pass. Commit e95cbaa.

## Round 6 (unsaved imports, deleted multi-select, date formats)

- Imported docs carry runtime-only `unsaved_import`: store::save and
  save_ids skip them, so prefs and the sync folder (derived from prefs via
  store::raw) never see them until Cmd-S (explicit_save clears the flag for
  the open doc's group, then flushes). Quitting discards them by
  non-persistence. Dot on sheet + group header while flagged. Native/agent
  docs unaffected (flag false). Deleted-while-unsaved stays in-session only.
- Recently Deleted multi-select: visible_table_ids dispatches on
  showing_deleted; delete_selected purges there (one batch confirmation,
  purge_selected), recover_selected restores; pill gains Recover; deleted
  entries get checks/tints, Cmd/Shift-click, batch context menu.
- Date formats: Format::{DateShort,DateLong,DateIso,Time,DateTime} (serde
  adds variants, old "Date" data intact), value::display patterns, is_date()
  for summary, Format menus (native + popup), toolbar name, agent enum.
  date::pattern gains h/H, minutes-after-hour mm/m, ss/s, AM/PM & A/P.
- Reinstalled 2026-12-25: prefs backup
  ~/Desktop/app.tables-prefs-backup-20261225-230301.json, prev build in
  ~/.Trash/Tables-prev-20261225-230301.app; duti confirms xlsx/csv still
  default to Tables after reinstall. 88 tests pass. Commit 4dabfa0.

## Round 7 (mockups v2 in Rex pane reviewed first, then implemented)

- Print (Cmd-P, Popover::Print anchored to toolbar "more"): hand-rolled
  vector PDF in src/print_sheet.rs (Helvetica widths table, cp1252 strings,
  pagination/fit/repeat-header/B&W/header-footer tokens), handed to Rune's
  native dialog (rune::print::print_pdf, main thread) or Save PDF. Full
  option set as mocked: area, actual%/fit-to, margin presets+custom steppers,
  paper/orientation, gridlines, repeat header, B&W, header/footer, page count.
- Filter: Sheet.hidden_rows (in undo snapshots, splice-remapped, sort clears,
  shift-cells clears criteria), Doc.filters (col -> allowed displayed values)
  + filter_mode persisted in Saved (serde defaults). Grid display mapping:
  Layer.y compresses past hidden, row_at_disp inverts, step() skips hidden,
  reveal/gutter/layer loops use display positions. Find skips hidden rows.
  UI: header funnels (grid letters), dropdown popover (sort rows, search,
  checklist with counts + blanks, OK/Cancel pending until apply), formula-bar
  criteria chips with per-column clear. Keys: Cmd/Ctrl+Shift+L toggle
  (arrows-only first press), right-click Filter by Selected Value/Clear.
- Insert/Delete: Sheet::shift_cells (Up/Down/Left/Right within rect);
  whole rows/cols via splice direct, partial via Popover shift picker
  (anchored to grid scroller top-center). Keys Ctrl+minus / Ctrl+plus
  (physical Ctrl arrives as Text on Mac — handled before the Command block).
- Edge keys: Ctrl+Arrows jump, Ctrl+Shift+Arrows extend-to-edge (all dirs);
  Cmd+Shift+Arrows keep table-selection extension.
- 96 tests pass. Reinstalled 2026-12-28 (see git log for commit).
