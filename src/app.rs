//! What the window shows, and the table-level things a person does: open, make, rename, undo.

use std::cell::Cell as StdCell;
use std::rc::Rc;

use rune::prefs::Prefs;
use rune::time::{SystemTime, UNIX_EPOCH};
use rune::{AppHandle, LocalTime, PopupMenuRequest, TextEdit, Tx, WindowHandle};

use crate::edit::Editing;
use crate::engine::{Calc, Cell, Pos, Rect, Sheet, date};
use crate::grid::{self, Band};
use crate::samples;
use crate::settings::Appearance;
use crate::store::{self, Deleted, Doc, Selection};
use crate::swipe::Swipe;

pub const APP_ID: &str = "app.tables";
/// Seconds of quiet after an edit before it's written.
const SAVE_AFTER: f64 = 0.4;
/// The zoom levels ⌘+ and ⌘− step through.
pub const ZOOM_STOPS: [f32; 16] = [
    0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0,
];
const UNDO_LIMIT: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Popover {
    TextColor,
    Fill,
    /// The apps whose agents can work in the tables.
    #[cfg(unix)]
    Agents,
    /// The find bar (⌘F): search the open sheet.
    Find,
    /// The print panel (⌘P).
    Print,
    /// A filter column's dropdown, anchored to its header funnel.
    Filter(u32),
    /// Shift-cells pickers for partial-selection ⌃− / ⌃+.
    ShiftDelete,
    ShiftInsert,
}

/// Cells on the clipboard, kept so a paste inside the app carries formulas and styles.
#[derive(Clone)]
pub struct Clip {
    /// The text also given to the system clipboard. Another app's copy replaces it there, and
    /// then this no longer applies.
    pub text: String,
    pub doc: String,
    pub rect: Rect,
    pub cells: Vec<Cell>,
    pub cut: bool,
}

/// What a held pointer is doing in the grid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hold {
    Select,
    Columns,
    Rows,
    /// Writing a reference into the formula being edited.
    Point(Pos),
    Fill(Rect),
    Resize {
        col: u32,
        from: f32,
    },
}

pub struct App {
    pub docs: Vec<Doc>,
    /// Index into `docs` of the table on screen.
    pub open: usize,
    pub calc: Calc,
    pub editing: Option<Editing>,
    /// The text being edited in a cell or the formula bar.
    pub input: TextEdit,
    pub title: TextEdit,
    pub search: TextEdit,
    /// The find bar's query and options, and the open sheet's current
    /// matches (reading order) for them; `find_applied` is the query the
    /// matches were last computed for, so poll can refresh on typing.
    pub find: TextEdit,
    pub find_applied: String,
    pub find_matches: Vec<Pos>,
    pub find_case: bool,
    pub find_whole: bool,
    /// Search formula text instead of displayed values.
    pub find_formulas: bool,
    /// The filter dropdown being edited: its column, the allowed values
    /// ticked in it (pending until OK), and its search field.
    pub filter_pending_col: Option<u32>,
    pub filter_pending: Vec<String>,
    pub filter_search: TextEdit,
    pub filter_focus_pending: bool,
    /// The rectangle and direction of an open shift-cells picker (⌃−/⌃+).
    pub shift_rect: Option<Rect>,
    pub shift_dir: crate::engine::Shift,
    /// The print panel's choices, and its header/footer text fields.
    pub print: crate::print_sheet::PrintSettings,
    pub print_header: TextEdit,
    pub print_footer: TextEdit,
    /// The find bar just opened and still owes its field a focus (taken
    /// on the next poll, once the panel is in the tree).
    pub find_focus_pending: bool,
    pub sidebar: bool,
    /// The grid's zoom (1.0 = actual size), from the ⌘+/⌘− stops in `ZOOM_STOPS`.
    pub zoom: f32,
    pub popover: Option<Popover>,
    /// A context menu on platforms without native ones.
    pub menu: Option<PopupMenuRequest>,
    pub swipe: Swipe,
    /// Deleted tables, newest first.
    pub deleted: Vec<Deleted>,
    /// The list shows the deleted tables instead.
    pub showing_deleted: bool,
    /// Workbook groups (by source file) collapsed in the sidebar.
    pub collapsed_groups: Vec<String>,
    /// Tables selected in the sidebar for batch deletion (⌘-click,
    /// ⇧-click, ⌘↑/⌘↓ navigation), by id. Empty in normal use.
    pub selected_tables: Vec<String>,
    /// The table a range selection grows from, and the one the keyboard
    /// cursor stands on. Both track clicks and ⌘↑/⌘↓ navigation.
    pub table_anchor: Option<String>,
    pub table_cursor: Option<String>,
    /// Tables deleted since the last edit, which Undo brings back, last one first.
    undeletes: Vec<String>,
    pub clip: Option<Clip>,
    pub hold: Option<Hold>,
    /// Return goes back to the column a run of Tabs began in.
    pub tab_from: Option<u32>,
    /// The grid's scroll offset, updated as it scrolls without redrawing the view.
    pub scroll: Rc<StdCell<[f32; 2]>>,
    /// The grid viewport's rect in the window.
    pub viewport: [f32; 4],
    /// The rows and columns currently drawn.
    pub band: Band,
    pub prefs: Prefs,
    /// Light, dark, or with the system, as chosen in Settings.
    pub appearance: Appearance,
    /// The running app's handle, set once the window is ready; background work
    /// (workbook imports) reports back through it.
    pub handle: Option<AppHandle<App>>,
    /// The Settings window while it is open.
    pub settings_window: Option<WindowHandle>,
    #[cfg(not(target_arch = "wasm32"))]
    pub link: crate::sync::Link,
    #[cfg(unix)]
    pub connect: crate::connect::Connect,
    #[cfg(unix)]
    pub updates: crate::update::Updates,
    /// The sidebar visibility last written to prefs; poll re-writes on change.
    sidebar_persisted: bool,
    /// When unsaved edits are due to be written, on the window's clock.
    save_at: Option<f64>,
    /// The ids of the tables those edits are in.
    unsaved: Vec<String>,
}

/// One sidebar row group: a standalone table at `docs[i]`, or a workbook's
/// sheets under a header. See [`App::sidebar_slots`].
pub enum SidebarSlot {
    Table(usize),
    Group(String, Vec<usize>),
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// The local date and time as a spreadsheet serial.
pub fn now_serial() -> f64 {
    let ms = now_ms();
    let offset = i64::from(LocalTime::at(ms).offset) * 1000;
    (ms + offset) as f64 / 86_400_000.0 + date::UNIX_EPOCH
}

/// Today's date as a serial, without the time of day.
pub fn today_serial() -> f64 {
    let l = LocalTime::at(now_ms());
    date::serial(i64::from(l.year), i64::from(l.month), i64::from(l.day))
}

impl App {
    pub fn launch() -> Self {
        Self::with(Prefs::open(APP_ID))
    }

    pub fn with(mut prefs: Prefs) -> Self {
        let saved = store::load(&prefs);
        let deleted = store::load_deleted(&mut prefs, now_ms());
        let fresh = saved.is_none();
        let mut docs = saved.unwrap_or_else(|| samples::all(now_ms()));
        if docs.is_empty() {
            docs.push(Doc::new(
                "first".into(),
                String::new(),
                now_ms(),
                Sheet::default(),
            ));
        }
        docs.sort_by_key(|d| std::cmp::Reverse(d.modified));
        // Sheets imported before groups existed carry their file in the title
        // ("Book – Sheet"): when several tables share that prefix they are
        // sheets of one workbook.
        let mut prefixes: std::collections::BTreeMap<String, usize> =
            std::collections::BTreeMap::new();
        for doc in docs.iter().filter(|d| d.group.is_none()) {
            if let Some((book, _)) = doc.title.split_once(" – ") {
                *prefixes.entry(book.to_string()).or_default() += 1;
            }
        }
        for doc in &mut docs {
            if doc.group.is_none()
                && let Some((book, _)) = doc.title.split_once(" – ")
                && prefixes.get(book).copied().unwrap_or(0) >= 2
            {
                doc.group = Some(book.to_string());
            }
        }
        let appearance = Appearance::load(&prefs);
        let sidebar = prefs.get::<String>("sidebar").is_none_or(|v| v == "1");
        // Stored as a percentage ("125" = 125%), like the formula bar shows.
        let zoom = prefs
            .get::<String>("zoom")
            .and_then(|v| v.parse::<f32>().ok())
            .map_or(1.0, |pct| (pct / 100.0).clamp(0.25, 4.0));
        let mut app = Self {
            docs,
            open: 0,
            calc: Calc::default(),
            editing: None,
            input: TextEdit::new(""),
            title: TextEdit::new(""),
            search: TextEdit::new(""),
            find: TextEdit::new(""),
            find_applied: String::new(),
            find_matches: Vec::new(),
            find_case: false,
            find_whole: false,
            find_formulas: false,
            filter_pending_col: None,
            filter_pending: Vec::new(),
            filter_search: TextEdit::new(""),
            filter_focus_pending: false,
            shift_rect: None,
            shift_dir: crate::engine::Shift::Up,
            print: crate::print_sheet::PrintSettings::default(),
            print_header: TextEdit::new(""),
            print_footer: TextEdit::new("Page &P of &N"),
            find_focus_pending: false,
            sidebar,
            zoom,
            popover: None,
            menu: None,
            swipe: Swipe::default(),
            deleted,
            showing_deleted: false,
            collapsed_groups: Vec::new(),
            selected_tables: Vec::new(),
            table_anchor: None,
            table_cursor: None,
            undeletes: Vec::new(),
            clip: None,
            hold: None,
            tab_from: None,
            scroll: Rc::default(),
            viewport: [0.0, 0.0, 900.0, 700.0],
            band: Band::default(),
            prefs,
            appearance,
            handle: None,
            settings_window: None,
            #[cfg(not(target_arch = "wasm32"))]
            link: Default::default(),
            #[cfg(unix)]
            connect: Default::default(),
            #[cfg(unix)]
            updates: Default::default(),
            sidebar_persisted: sidebar,
            save_at: None,
            unsaved: Vec::new(),
        };
        if fresh {
            for doc in &app.docs {
                store::save(&mut app.prefs, doc);
            }
            store::save_ids(&mut app.prefs, &app.docs);
        }
        #[cfg(not(target_arch = "wasm32"))]
        app.load_link();
        app.show(0);
        app
    }

    pub fn doc(&self) -> &Doc {
        &self.docs[self.open]
    }

    pub fn doc_mut(&mut self) -> &mut Doc {
        &mut self.docs[self.open]
    }

    pub fn sheet(&self) -> &Sheet {
        &self.doc().sheet
    }

    pub fn sel(&self) -> Selection {
        self.doc().sel
    }

    fn show(&mut self, i: usize) {
        self.open = i;
        self.title = TextEdit::new(self.doc().title.clone());
        self.editing = None;
        self.popover = None;
        self.hold = None;
        self.tab_from = None;
        self.scroll.set([0.0, 0.0]);
        self.recalc();
        self.band = grid::band(self);
    }

    pub fn recalc(&mut self) {
        let sheet = self.doc().sheet.clone();
        self.calc.run(&sheet, now_serial());
    }

    /// Runs one undoable change to the open table.
    pub fn change(&mut self, tx: &mut Tx, f: impl FnOnce(&mut Sheet)) {
        self.change_at(self.open, tx, f);
    }

    /// Runs one undoable change to the table at `i`, which then heads the list.
    pub fn change_at(&mut self, i: usize, tx: &mut Tx, f: impl FnOnce(&mut Sheet)) {
        let doc = &mut self.docs[i];
        let before = (doc.sheet.clone(), doc.sel);
        f(&mut doc.sheet);
        if doc.sheet == before.0 {
            return;
        }
        doc.select(doc.sel);
        doc.undo.push(before);
        if doc.undo.len() > UNDO_LIMIT {
            doc.undo.remove(0);
        }
        doc.redo.clear();
        self.touched_at(i, tx);
        if self.popover == Some(Popover::Find) {
            self.refind();
        }
    }

    fn touched(&mut self, tx: &mut Tx) {
        self.touched_at(self.open, tx);
    }

    /// Marks a table edited now, which moves it to the top of the list.
    pub fn touched_at(&mut self, i: usize, tx: &mut Tx) {
        self.undeletes.clear();
        let mut doc = self.docs.remove(i);
        doc.modified = now_ms();
        if !self.unsaved.contains(&doc.id) {
            self.unsaved.push(doc.id.clone());
        }
        self.docs.insert(0, doc);
        if i == self.open {
            self.open = 0;
            self.recalc();
            self.band = grid::band(self);
        } else if i > self.open {
            self.open += 1;
        }
        let due = tx.clock() + SAVE_AFTER;
        self.save_at = Some(due);
        tx.wake_at(due);
    }

    pub fn undo(&mut self, tx: &mut Tx, redo: bool) {
        if !redo && let Some(id) = self.undeletes.pop() {
            self.showing_deleted = false;
            self.restore(&id, tx);
            return;
        }
        let doc = self.doc_mut();
        let (from, to) = if redo {
            (&mut doc.redo, &mut doc.undo)
        } else {
            (&mut doc.undo, &mut doc.redo)
        };
        let Some((sheet, sel)) = from.pop() else {
            return;
        };
        to.push((
            std::mem::replace(&mut doc.sheet, sheet),
            std::mem::replace(&mut doc.sel, sel),
        ));
        self.touched(tx);
        if self.popover == Some(Popover::Find) {
            self.refind();
        }
        grid::reveal(self, self.sel().active, tx);
    }

    /// Sets the zoom, remembering it in prefs for the next launch.
    pub fn set_zoom(&mut self, zoom: f32) {
        self.zoom = zoom.clamp(0.25, 4.0);
        let pct = (self.zoom * 100.0).round() as i32;
        self.prefs.set("zoom", &pct.to_string()).ok();
    }

    pub fn zoom_in(&mut self) {
        if let Some(stop) = ZOOM_STOPS.iter().find(|s| **s > self.zoom + 0.001) {
            self.set_zoom(*stop);
        }
    }

    pub fn zoom_out(&mut self) {
        if let Some(stop) = ZOOM_STOPS.iter().rev().find(|s| **s < self.zoom - 0.001) {
            self.set_zoom(*stop);
        }
    }

    /// Writes unsaved edits once they are due. Runs every frame.
    pub fn poll(&mut self, clock: f64, tx: &mut Tx) -> bool {
        // The sidebar's visibility is remembered across launches, however
        // it was last changed (toggle, Deleted view, agents panel).
        if self.sidebar != self.sidebar_persisted {
            self.sidebar_persisted = self.sidebar;
            let shown = if self.sidebar { "1" } else { "0" };
            self.prefs.set("sidebar", &shown.to_string()).ok();
        }
        // Typing in the find field cannot call back here, so a changed
        // query is picked up on the next frame instead; a just-opened bar
        // takes focus then too, once its field is in the tree.
        if self.popover == Some(Popover::Find) {
            if self.find.text != self.find_applied {
                self.refind();
            }
            if self.find_focus_pending {
                self.find_focus_pending = false;
                // Not "find": that key is the toolbar button the panel anchors to.
                tx.focus("find-field", false);
            }
        } else {
            self.find_focus_pending = false;
        }
        if matches!(self.popover, Some(Popover::Filter(_))) {
            if self.filter_focus_pending {
                self.filter_focus_pending = false;
                tx.focus("filter-search", false);
            }
        } else {
            self.filter_focus_pending = false;
        }
        match self.save_at {
            Some(due) if clock >= due => self.save(),
            Some(due) => tx.wake_at(due),
            None => {}
        }
        self.poll_swipe(clock, tx)
    }

    pub fn save(&mut self) {
        if self.save_at.take().is_some() {
            for id in std::mem::take(&mut self.unsaved) {
                if let Some(doc) = self.docs.iter().find(|d| d.id == id) {
                    store::save(&mut self.prefs, doc);
                }
            }
            store::save_ids(&mut self.prefs, &self.docs);
            #[cfg(not(target_arch = "wasm32"))]
            self.tables_saved();
        }
    }

    /// Opens or closes the find bar (⌘F), focusing its field when opening.
    pub fn toggle_find(&mut self, _tx: &mut Tx) {
        if self.popover == Some(Popover::Find) {
            self.popover = None;
            self.find_focus_pending = false;
        } else {
            self.popover = Some(Popover::Find);
            self.refind();
            self.find_focus_pending = true;
        }
    }

    /// Recomputes the open sheet's matches for the current query and options.
    /// In Values mode a cell matches by what it shows; in Formulas mode by
    /// its input text. Case-insensitive substring unless the options say
    /// otherwise. Matches come back in reading order (row, then column).
    pub fn refind(&mut self) {
        self.find_applied = self.find.text.clone();
        let query = self.find.text.clone();
        if query.is_empty() {
            self.find_matches = Vec::new();
            return;
        }
        let needle = if self.find_case {
            query
        } else {
            query.to_lowercase()
        };
        let sheet = self.sheet();
        let mut matches = Vec::new();
        for (&p, cell) in sheet
            .cells()
            .iter()
            .filter(|&(p, _)| !sheet.is_hidden(p.row))
        {
            let haystack = if self.find_formulas {
                cell.input.to_string()
            } else {
                self.calc.display(sheet, p)
            };
            let hit = if self.find_whole {
                if self.find_case {
                    haystack == needle
                } else {
                    haystack.to_lowercase() == needle
                }
            } else if self.find_case {
                haystack.contains(&needle)
            } else {
                haystack.to_lowercase().contains(&needle)
            };
            if hit {
                matches.push(p);
            }
        }
        matches.sort_by_key(|p| (p.row, p.col));
        self.find_matches = matches;
    }

    /// Moves the active cell to the next (or previous) match, wrapping
    /// around, and scrolls it into view. Matches are refreshed first, so
    /// stepping is never stale even if the sheet changed under the bar.
    pub fn find_step(&mut self, forward: bool, tx: &mut Tx) {
        self.refind();
        if self.find_matches.is_empty() {
            return;
        }
        let at = |p: &Pos| (p.row, p.col);
        let here = at(&self.sel().active);
        let pos = if forward {
            self.find_matches
                .iter()
                .find(|p| at(p) > here)
                .copied()
                .unwrap_or(self.find_matches[0])
        } else {
            self.find_matches
                .iter()
                .rev()
                .find(|p| at(p) < here)
                .copied()
                .unwrap_or(*self.find_matches.last().expect("non-empty above"))
        };
        // Selecting clears popovers and stepping as a command drops the
        // field's focus; put both back so the bar survives a step and
        // Enter keeps stepping from the field.
        let find_open = self.popover == Some(Popover::Find);
        self.select(pos, pos);
        if find_open {
            self.popover = Some(Popover::Find);
            self.find_focus_pending = true;
        }
        grid::reveal(self, pos, tx);
    }

    /// Saves now (⌘S): an imported table (and its whole workbook group)
    /// becomes a Tables table — written to storage and the sync folder —
    /// and stops carrying the unsaved dot. Until this is pressed, opening
    /// a file persists nothing, and quitting discards the import unsaved.
    pub fn explicit_save(&mut self, tx: &mut Tx) {
        self.settle(tx);
        let (open_id, group) = (self.doc().id.clone(), self.doc().group.clone());
        let targets: Vec<String> = self
            .docs
            .iter()
            .filter(|d| {
                d.unsaved_import && (d.id == open_id || (group.is_some() && d.group == group))
            })
            .map(|d| d.id.clone())
            .collect();
        if targets.is_empty() {
            return;
        }
        for doc in &mut self.docs {
            if targets.contains(&doc.id) {
                doc.unsaved_import = false;
            }
        }
        for id in &targets {
            if !self.unsaved.contains(id) {
                self.unsaved.push(id.clone());
            }
        }
        if self.save_at.is_none() {
            self.save_at = Some(tx.clock());
        }
        self.save();
    }

    /// Recomputes which rows the open table's filter criteria hide, from
    /// the values now showing. The header row (when there is one) always shows.
    pub fn apply_filters(&mut self) {
        let hidden: std::collections::BTreeSet<u32> = {
            let sheet = self.sheet();
            let first = if sheet.header { 1 } else { 0 };
            let used = sheet.used().1;
            let filters = &self.doc().filters;
            (first..used)
                .filter(|&row| {
                    filters.iter().any(|(&col, allowed)| {
                        !allowed
                            .iter()
                            .any(|v| v == &self.calc.display(sheet, Pos::new(col, row)))
                    })
                })
                .collect()
        };
        self.doc_mut().sheet.hidden_rows = hidden;
    }

    /// ⌘⇧L / ⌃⇧L: turn filter mode on (funnels on the header, re-applying
    /// any saved criteria) or off (criteria and hidden rows cleared).
    pub fn toggle_filter_mode(&mut self, tx: &mut Tx) {
        let on = !self.doc().filter_mode;
        {
            let doc = self.doc_mut();
            doc.filter_mode = on;
            if !on {
                doc.filters.clear();
                doc.sheet.hidden_rows.clear();
            }
        }
        if on && !self.doc().filters.is_empty() {
            self.apply_filters();
        }
        self.touched(tx);
    }

    /// Filters the active cell's column to its displayed value, from the
    /// cell's right-click menu. Other columns' criteria stay.
    pub fn filter_by_selected(&mut self, tx: &mut Tx) {
        let at = self.sel().active;
        let value = self.calc.display(self.sheet(), at);
        {
            let doc = self.doc_mut();
            doc.filter_mode = true;
            doc.filters.insert(at.col, vec![value]);
        }
        self.apply_filters();
        self.touched(tx);
    }

    /// Clears all criteria (rows show again) but leaves filter mode on,
    /// funnels and all — Excel's Clear in the filter menu.
    pub fn clear_filter(&mut self, tx: &mut Tx) {
        {
            let doc = self.doc_mut();
            doc.filters.clear();
            doc.sheet.hidden_rows.clear();
        }
        self.touched(tx);
    }

    /// Clears one column's criterion (its chip's ✕), then re-applies the rest.
    pub fn clear_filter_column(&mut self, col: u32, tx: &mut Tx) {
        self.doc_mut().filters.remove(&col);
        self.apply_filters();
        self.touched(tx);
    }

    /// The distinct displayed values in a column over its data rows, with
    /// counts, in list order: numbers numerically when every value is one,
    /// blanks last either way.
    pub fn filter_values(&self, col: u32) -> Vec<(String, usize)> {
        let sheet = self.sheet();
        let first = if sheet.header { 1 } else { 0 };
        let used = sheet.used().1;
        let mut counts: std::collections::BTreeMap<String, usize> =
            std::collections::BTreeMap::new();
        for row in first..used {
            *counts
                .entry(self.calc.display(sheet, Pos::new(col, row)))
                .or_default() += 1;
        }
        let numeric = counts
            .keys()
            .filter(|v| !v.is_empty())
            .all(|v| v.parse::<f64>().is_ok());
        let mut values: Vec<(String, usize)> = counts.into_iter().collect();
        values.sort_by(|(a, _), (b, _)| {
            b.is_empty().cmp(&a.is_empty()).then_with(|| {
                match (a.parse::<f64>(), b.parse::<f64>()) {
                    (Ok(x), Ok(y)) if numeric => {
                        x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal)
                    }
                    _ => a.cmp(b),
                }
            })
        });
        values
    }

    /// Opens a column's filter dropdown with its current criteria ticked
    /// (or every value, when the column is unfiltered).
    pub fn open_filter_dropdown(&mut self, col: u32) {
        self.filter_pending_col = Some(col);
        self.filter_pending = self.doc().filters.get(&col).cloned().unwrap_or_else(|| {
            self.filter_values(col)
                .into_iter()
                .map(|(v, _)| v)
                .collect()
        });
        self.filter_search = TextEdit::new("");
        self.popover = Some(Popover::Filter(col));
        self.filter_focus_pending = true;
    }

    /// OK in the dropdown: store the ticked values as the column's criterion
    /// (all values ticked = no criterion), re-apply, and close.
    pub fn apply_filter_dropdown(&mut self, tx: &mut Tx) {
        let Some(col) = self.filter_pending_col.take() else {
            return;
        };
        let pending = std::mem::take(&mut self.filter_pending);
        let all: Vec<String> = self
            .filter_values(col)
            .into_iter()
            .map(|(v, _)| v)
            .collect();
        let all_ticked = all.iter().all(|v| pending.contains(v));
        {
            let doc = self.doc_mut();
            doc.filter_mode = true;
            if all_ticked {
                doc.filters.remove(&col);
            } else {
                doc.filters.insert(col, pending);
            }
        }
        self.popover = None;
        self.apply_filters();
        self.touched(tx);
    }

    /// Opens the shift-cells picker for the current selection (⌃−/⌃+ on a
    /// partial selection), defaulting to up for delete, down for insert.
    pub fn open_shift_picker(&mut self, delete: bool) {
        self.shift_rect = Some(self.sel().rect());
        self.shift_dir = if delete {
            crate::engine::Shift::Up
        } else {
            crate::engine::Shift::Down
        };
        self.popover = Some(if delete {
            Popover::ShiftDelete
        } else {
            Popover::ShiftInsert
        });
    }

    /// Applies the picker's shift inside the remembered rectangle and
    /// closes. Shifting cells scrambles filter positions, so criteria go.
    pub fn apply_shift(&mut self, tx: &mut Tx) {
        let Some(rect) = self.shift_rect.take() else {
            return;
        };
        let dir = self.shift_dir;
        self.popover = None;
        self.doc_mut().filters.clear();
        self.change(tx, |s| {
            s.hidden_rows.clear();
            s.shift_cells(rect, dir);
        });
    }

    /// Folds or unfolds one workbook group in the sidebar.
    pub fn toggle_group(&mut self, group: &str) {
        if let Some(at) = self.collapsed_groups.iter().position(|g| g == group) {
            self.collapsed_groups.remove(at);
        } else {
            self.collapsed_groups.push(group.to_string());
        }
    }

    /// Leaves whatever is being edited, keeping it.
    pub fn settle(&mut self, tx: &mut Tx) {
        self.commit(tx);
        self.rename(tx);
        self.save();
    }

    pub fn select_doc(&mut self, id: &str, tx: &mut Tx) {
        self.swipe.close();
        if self.doc().id == id {
            return;
        }
        self.settle(tx);
        if let Some(i) = self.docs.iter().position(|d| d.id == id) {
            self.show(i);
            tx.scroll_to_instant(grid::SCROLLER, 0.0, 0.0);
            tx.blur();
            tx.instant();
        }
    }

    pub fn new_doc(&mut self, title: &str, sheet: Sheet, tx: &mut Tx) {
        self.swipe.close();
        self.settle(tx);
        self.search.clear();
        self.showing_deleted = false;
        self.add_doc(title, sheet);
        self.show(0);
        self.touched(tx);
        tx.scroll_to_instant(grid::SCROLLER, 0.0, 0.0);
        tx.blur();
        tx.instant();
    }

    /// Puts several new tables at the top of the list, in the order given, and opens
    /// the first: an imported workbook's sheets, each its own table, grouped
    /// under their source file. Every one is marked unsaved, so the next save
    /// writes them all, not just the open one.
    #[cfg(all(feature = "workbooks", not(target_arch = "wasm32")))]
    pub fn new_docs(&mut self, docs: Vec<(String, Sheet)>, group: Option<String>, tx: &mut Tx) {
        if docs.is_empty() {
            return;
        }
        self.swipe.close();
        self.settle(tx);
        self.search.clear();
        self.showing_deleted = false;
        let count = docs.len();
        for (title, sheet) in docs.into_iter().rev() {
            self.add_doc(&title, sheet);
        }
        for doc in &mut self.docs[..count] {
            doc.group = group.clone();
            doc.unsaved_import = true;
            if !self.unsaved.contains(&doc.id) {
                self.unsaved.push(doc.id.clone());
            }
        }
        self.show(0);
        self.touched(tx);
        tx.scroll_to_instant(grid::SCROLLER, 0.0, 0.0);
        tx.blur();
        tx.instant();
    }

    /// Puts a new table at the top of the list, leaving the open one on screen.
    pub fn add_doc(&mut self, title: &str, sheet: Sheet) {
        let now = now_ms();
        let mut id = now;
        while self.docs.iter().any(|d| d.id == id.to_string()) {
            id += 1;
        }
        self.docs
            .insert(0, Doc::new(id.to_string(), title.into(), now, sheet));
        self.open += 1;
    }

    pub fn duplicate_doc(&mut self, id: &str, tx: &mut Tx) {
        self.settle(tx);
        if let Some(d) = self.docs.iter().find(|d| d.id == id) {
            let (title, sheet) = (format!("{} copy", d.title), d.sheet.clone());
            self.new_doc(&title, sheet, tx);
        }
    }

    pub fn delete_doc(&mut self, id: &str, tx: &mut Tx) {
        self.swipe.close();
        self.settle(tx);
        self.selected_tables.retain(|t| t != id);
        if self.table_anchor.as_deref() == Some(id) {
            self.table_anchor = None;
        }
        if self.table_cursor.as_deref() == Some(id) {
            self.table_cursor = None;
        }
        if let Some(i) = self.docs.iter().position(|d| d.id == id) {
            self.remove_doc(i, tx);
            self.undeletes.push(id.into());
            #[cfg(not(target_arch = "wasm32"))]
            self.tables_saved();
        }
    }

    /// Moves the table at `i` to the deleted ones.
    pub fn remove_doc(&mut self, i: usize, tx: &mut Tx) {
        let was_open = i == self.open;
        let doc = self.docs.remove(i);
        self.deleted.insert(0, Deleted { doc, at: now_ms() });
        store::save_deleted(&mut self.prefs, &self.deleted);
        if self.docs.is_empty() {
            self.docs.push(Doc::new(
                now_ms().to_string(),
                String::new(),
                now_ms(),
                Sheet::default(),
            ));
            store::save(&mut self.prefs, &self.docs[0]);
        }
        store::save_ids(&mut self.prefs, &self.docs);
        if was_open {
            self.show(i.min(self.docs.len() - 1));
            tx.scroll_to_instant(grid::SCROLLER, 0.0, 0.0);
        } else if i < self.open {
            self.open -= 1;
        }
    }

    /// Puts a deleted table back in the list where its date places it, and opens it.
    pub fn restore(&mut self, id: &str, tx: &mut Tx) {
        let Some(k) = self.deleted.iter().position(|d| d.doc.id == id) else {
            return;
        };
        self.swipe.close();
        self.settle(tx);
        self.undeletes.retain(|u| u != id);
        self.selected_tables.retain(|t| t != id);
        if self.table_anchor.as_deref() == Some(id) {
            self.table_anchor = None;
        }
        if self.table_cursor.as_deref() == Some(id) {
            self.table_cursor = None;
        }
        let doc = self.deleted.remove(k).doc;
        store::save_deleted(&mut self.prefs, &self.deleted);
        if self.deleted.is_empty() {
            self.showing_deleted = false;
        }
        let i = (self.docs.iter())
            .position(|d| d.modified < doc.modified)
            .unwrap_or(self.docs.len());
        self.docs.insert(i, doc);
        store::save_ids(&mut self.prefs, &self.docs);
        #[cfg(not(target_arch = "wasm32"))]
        self.tables_saved();
        self.show(i);
        tx.scroll_to_instant(grid::SCROLLER, 0.0, 0.0);
        tx.blur();
        tx.instant();
    }

    /// Deletes a deleted table for good.
    pub fn purge(&mut self, id: &str, _: &mut Tx) {
        self.swipe.close();
        self.undeletes.retain(|u| u != id);
        self.selected_tables.retain(|t| t != id);
        if self.table_anchor.as_deref() == Some(id) {
            self.table_anchor = None;
        }
        if self.table_cursor.as_deref() == Some(id) {
            self.table_cursor = None;
        }
        self.deleted.retain(|d| d.doc.id != id);
        store::remove(&mut self.prefs, id);
        store::save_deleted(&mut self.prefs, &self.deleted);
        if self.deleted.is_empty() {
            self.showing_deleted = false;
        }
    }

    /// Purges every selected deleted table for good, after one
    /// confirmation for the batch (a single table there asks by itself,
    /// through its menu). Where no dialog can be shown, as in tests and
    /// browsers, it purges straight away like the single-table path.
    pub fn purge_selected(&mut self, tx: &mut Tx) {
        if self.selected_tables.is_empty() {
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let n = self.selected_tables.len();
            let answer = rune::MessageDialog::new(format!(
                "Are you sure you want to delete {n} tables permanently?"
            ))
            .detail("You cannot undo this action.")
            .button(rune::MessageButton::default_action("Delete"))
            .button(rune::MessageButton::cancel("Cancel"))
            .try_show();
            if answer.is_supported() && answer.clicked() != Some(0) {
                return;
            }
        }
        let ids = std::mem::take(&mut self.selected_tables);
        self.table_anchor = None;
        self.table_cursor = None;
        for id in &ids {
            self.purge(id, tx);
        }
    }

    /// Brings every selected deleted table back, opening the last one
    /// each restore lands on, as single restores do.
    pub fn recover_selected(&mut self, tx: &mut Tx) {
        let ids = std::mem::take(&mut self.selected_tables);
        self.table_anchor = None;
        self.table_cursor = None;
        for id in &ids {
            self.restore(id, tx);
        }
    }

    /// Whether a table has edits still to be written.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn is_unsaved(&self, id: &str) -> bool {
        self.unsaved.iter().any(|u| u == id)
    }

    /// Whether the title field holds a name still being typed.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn is_renaming(&self) -> bool {
        self.title.text.trim() != self.doc().title
    }

    /// Replaces a table with a version from elsewhere, or adds it.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn take(&mut self, id: &str, saved: store::Saved) {
        let (title, modified) = (saved.title.clone(), saved.modified);
        let sheet = saved.sheet();
        let Some(i) = self.docs.iter().position(|d| d.id == id) else {
            // An edit elsewhere outlives deleting it here.
            if self.deleted.iter().any(|d| d.doc.id == id) {
                self.deleted.retain(|d| d.doc.id != id);
                self.undeletes.retain(|u| u != id);
                store::save_deleted(&mut self.prefs, &self.deleted);
            }
            let doc = Doc::new(id.into(), title, modified, sheet);
            store::save(&mut self.prefs, &doc);
            self.docs.push(doc);
            return;
        };
        if i == self.open && !self.is_renaming() {
            self.title = TextEdit::new(title.clone());
        }
        let doc = &mut self.docs[i];
        (doc.title, doc.modified) = (title, modified);
        doc.undo
            .push((std::mem::replace(&mut doc.sheet, sheet), doc.sel));
        doc.redo.clear();
        doc.select(doc.sel);
        store::save(&mut self.prefs, doc);
        if i == self.open {
            self.recalc();
            self.band = grid::band(self);
        }
    }

    /// Takes the title field's text as the open table's name.
    pub fn rename(&mut self, tx: &mut Tx) {
        let title = self.title.text.trim().to_string();
        if title != self.doc().title {
            self.doc_mut().title = title;
            self.touched(tx);
        }
    }

    /// Names the table at `i`, unless the title field holds a name still being typed.
    pub fn rename_at(&mut self, i: usize, title: &str, tx: &mut Tx) -> Result<(), String> {
        if i == self.open {
            if self.title.text.trim() != self.docs[i].title {
                return Err("The person is renaming this table. Try again shortly.".into());
            }
            self.title = TextEdit::new(title);
        }
        if self.docs[i].title != title {
            self.docs[i].title = title.into();
            self.touched_at(i, tx);
        }
        Ok(())
    }

    /// The sidebar's rows in display order: standalone tables, and workbook
    /// groups (header name with its sheet indexes) at their first sheet's
    /// place. Indices are into `docs`. Search-filtered like [`App::listed`];
    /// meaningless while showing deleted tables (callers guard).
    pub fn sidebar_slots(&self) -> Vec<SidebarSlot> {
        let mut slots: Vec<SidebarSlot> = Vec::new();
        for doc in self.listed() {
            let Some(i) = self.docs.iter().position(|d| d.id == doc.id) else {
                continue;
            };
            match &doc.group {
                Some(group) => {
                    let mut found = false;
                    for slot in &mut slots {
                        if let SidebarSlot::Group(name, kids) = slot
                            && name == group
                        {
                            kids.push(i);
                            found = true;
                            break;
                        }
                    }
                    if !found {
                        slots.push(SidebarSlot::Group(group.clone(), vec![i]));
                    }
                }
                None => slots.push(SidebarSlot::Table(i)),
            }
        }
        slots
    }

    /// Every table the sidebar shows, in display order, folded groups'
    /// sheets skipped: the list ⌘↑/⌘↓ walks and ranges are taken over.
    /// In Recently Deleted these are the deleted tables that match the
    /// search, in list order (selection there purges/recovers, never opens).
    pub fn visible_table_ids(&self) -> Vec<String> {
        if self.showing_deleted {
            return self.listed().map(|d| d.id.clone()).collect();
        }
        let mut ids = Vec::new();
        for slot in self.sidebar_slots() {
            match slot {
                SidebarSlot::Table(i) => ids.push(self.docs[i].id.clone()),
                SidebarSlot::Group(name, kids) => {
                    if !self.collapsed_groups.contains(&name) {
                        ids.extend(kids.into_iter().map(|i| self.docs[i].id.clone()));
                    }
                }
            }
        }
        ids
    }

    /// Drops the sidebar selection and its anchor/cursor.
    pub fn clear_table_selection(&mut self) {
        self.selected_tables.clear();
        self.table_anchor = None;
        self.table_cursor = None;
    }

    /// Toggles one table in the sidebar selection (⌘-click).
    pub fn toggle_table(&mut self, id: &str) {
        if let Some(at) = self.selected_tables.iter().position(|t| t == id) {
            self.selected_tables.remove(at);
        } else {
            self.selected_tables.push(id.to_string());
        }
        self.table_anchor = Some(id.to_string());
        self.table_cursor = Some(id.to_string());
    }

    /// Selects the visible tables from the anchor through `id` (⇧-click,
    /// ⇧⌘↑/⌘↓). The anchor itself does not move.
    pub fn select_range_to(&mut self, id: &str) {
        let ids = self.visible_table_ids();
        let Some(to) = ids.iter().position(|t| t == id) else {
            return;
        };
        let from = self
            .table_anchor
            .as_ref()
            .and_then(|a| ids.iter().position(|t| t == a))
            .unwrap_or_else(|| ids.iter().position(|t| *t == self.doc().id).unwrap_or(to));
        let (lo, hi) = (from.min(to), from.max(to));
        self.selected_tables = ids[lo..=hi].to_vec();
        self.table_cursor = Some(id.to_string());
    }

    /// Selects every table the sidebar currently shows (⌘A in selection mode).
    pub fn select_all_tables(&mut self) {
        self.selected_tables = self.visible_table_ids();
    }

    /// Opens the previous/next visible table (⌘↑/⌘↓), or extends the
    /// selection to it (⇧⌘↑/⌘↓).
    pub fn move_table(&mut self, step: i32, extend: bool, tx: &mut Tx) {
        let ids = self.visible_table_ids();
        if ids.is_empty() {
            return;
        }
        let at = |id: &str| ids.iter().position(|t| t == id);
        let current = self
            .table_cursor
            .as_ref()
            .and_then(|c| at(c))
            .unwrap_or_else(|| at(&self.doc().id).unwrap_or(0));
        let to = (current as i32 + step).clamp(0, ids.len() as i32 - 1) as usize;
        let target = ids[to].clone();
        if extend {
            if self.table_anchor.is_none() {
                self.table_anchor = Some(ids[current].clone());
            }
            self.select_range_to(&target);
        } else {
            self.table_anchor = Some(target.clone());
            self.table_cursor = Some(target.clone());
            self.selected_tables = vec![target.clone()];
            self.select_doc(&target, tx);
        }
    }

    /// Deletes every selected table, to Recently Deleted like any other
    /// deletion. The selection is consumed whether or not ids still exist.
    /// In Recently Deleted the same key purges the selection for good
    /// (after one confirmation for the batch; see `purge_selected`).
    pub fn delete_selected(&mut self, tx: &mut Tx) {
        if self.showing_deleted {
            self.purge_selected(tx);
            return;
        }
        let ids = std::mem::take(&mut self.selected_tables);
        self.table_anchor = None;
        self.table_cursor = None;
        for id in &ids {
            self.delete_doc(id, tx);
        }
        self.table_cursor = Some(self.doc().id.clone());
    }

    /// The tables that match the search, in list order.
    pub fn listed(&self) -> impl Iterator<Item = &Doc> {
        let q = self.search.text.trim().to_lowercase();
        let docs: Box<dyn Iterator<Item = &Doc>> = if self.showing_deleted {
            Box::new(self.deleted.iter().map(|d| &d.doc))
        } else {
            Box::new(self.docs.iter())
        };
        docs.filter(move |d| {
            q.is_empty()
                || d.title.to_lowercase().contains(&q)
                || d.sheet
                    .cells()
                    .values()
                    .any(|c| c.input.to_lowercase().contains(&q))
        })
    }
}
