//! Commands from keys, menus and the toolbar, and moving around the grid.

use rune::{Key, KeyEvent, PopupItem, PopupMenu, Tx};

use crate::app::{App, Clip, Popover};
use crate::edit::Place;
use crate::engine::{
    Cell, Format, HAlign, Pos, Rect, Splice, Style, Tint, Value, col_name, delimited,
};
use crate::grid;
use crate::store::Selection;

impl App {
    pub fn select(&mut self, active: Pos, far: Pos) {
        self.doc_mut().select(Selection { active, far });
        self.popover = None;
    }

    /// Moves the active cell, or the selection's far corner when extending.
    pub fn go(&mut self, step: (i32, i32), extend: bool, tx: &mut Tx) {
        let sel = self.sel();
        let to = grid::step(
            self.sheet(),
            if extend { sel.far } else { sel.active },
            step,
        );
        self.select(if extend { sel.active } else { to }, to);
        self.tab_from = None;
        grid::reveal(self, to, tx);
    }

    /// Jumps to the end of the run of filled cells, as Command-arrow does.
    fn jump(&mut self, step: (i32, i32), extend: bool, tx: &mut Tx) {
        let sel = self.sel();
        let sheet = self.sheet();
        let filled = |p: Pos| !sheet.input(p).is_empty();
        let mut p = if extend { sel.far } else { sel.active };
        let first = grid::step(sheet, p, step);
        let within = filled(p) && filled(first);
        p = first;
        loop {
            let next = grid::step(sheet, p, step);
            if next == p || (within && !filled(next)) || (!within && filled(p)) {
                break;
            }
            p = next;
        }
        self.select(if extend { sel.active } else { p }, p);
        grid::reveal(self, p, tx);
    }

    /// After Return: down a row, back to where a run of Tabs began.
    pub fn next_row(&mut self, back: bool, tx: &mut Tx) {
        let from = self.tab_from.take();
        if let Some(col) = from.filter(|_| !back) {
            let row = self.sel().active.row;
            self.select(Pos::new(col, row), Pos::new(col, row));
        }
        self.go((0, if back { -1 } else { 1 }), false, tx);
    }

    pub fn next_col(&mut self, back: bool, tx: &mut Tx) {
        let from = self.tab_from.unwrap_or(self.sel().active.col);
        self.go((if back { -1 } else { 1 }, 0), false, tx);
        self.tab_from = Some(from);
    }

    /// Keys no text field took.
    pub fn key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        self.swipe.close();
        let (shift, cmd) = (ev.mods.shift, ev.mods.cmd);
        // Physical Control is its own modifier on the Mac (elsewhere it is
        // the primary ⌘, and the Command arms below take it): ⌃⇧L toggles
        // the filter, ⌃−/⌃+ delete/insert rows, columns or shifted cells.
        // Ctrl+letters arrive as Text there, not Command, so this runs first.
        if ev.mods.ctrl && !ev.mods.cmd {
            let ch = match &ev.key {
                Key::Command(c) => Some(*c),
                Key::Text(t) if t.chars().count() == 1 => t.chars().next(),
                _ => None,
            };
            if let Some(ch) = ch {
                if ch == 'l' && shift {
                    self.commit(tx);
                    self.toggle_filter_mode(tx);
                    return true;
                }
                if ch == '-' {
                    self.commit(tx);
                    self.delete_keys(tx);
                    return true;
                }
                if ch == '+' || ch == '=' {
                    self.commit(tx);
                    self.insert_keys(tx);
                    return true;
                }
            }
        }
        if let Key::Command(c) = &ev.key {
            // With a sidebar selection, ⌘A selects every visible table
            // instead of every cell; Esc (below) leaves that mode.
            if *c == 'a' && !shift && !self.selected_tables.is_empty() {
                self.select_all_tables();
                return true;
            }

            let id = match (c, shift) {
                ('n', false) => "new",
                ('o', false) => "import",
                (',', _) => "settings",
                ('\\', _) | ('/', _) => "sidebar",
                ('s', false) => "save",
                ('f', false) => "find",
                ('g', false) => "find-next",
                ('g', true) => "find-prev",
                ('l', true) => "filter-toggle",
                ('p', false) => "print",
                ('+', _) | ('=', false) => "zoom-in",
                ('-', _) => "zoom-out",
                ('0', false) => "zoom-reset",
                _ if tx.text_focused() => return false,
                ('z', false) => "undo",
                ('z', true) | ('y', _) => "redo",
                ('c', _) => "copy",
                ('x', _) => "cut",
                ('b', _) => "bold",
                ('i', _) => "italic",
                ('t', false) => "sum",
                ('d', _) => "fill-down",
                ('r', _) => "fill-right",
                ('a', _) => "select-all",
                // The number formats Excel puts on ⌘⇧4/5/3.
                ('$', true) => "currency",
                ('%', true) => "percent",
                ('#', true) => "date",
                // Excel's date/time stamps.
                (';', false) => "today",
                (':', _) | (';', true) => "now",
                ('\'', false) => "copy-above",
                _ => return false,
            };
            return self.command(id, tx);
        }
        if tx.text_focused() || self.editing.is_some() {
            return false;
        }
        // ⌃↑↓←→ jump to the data edge, ⌃⇧ extends the selection there
        // (Excel's Ctrl+Arrows; ⌘⇧↑/⌘↓ keep walking sidebar tables below).
        if ev.mods.ctrl
            && !ev.mods.cmd
            && let Some(step) = grid::arrow(&ev.key)
        {
            self.jump(step, shift, tx);
            return true;
        }
        // ⌘↑/⌘↓ walk the sidebar's tables (⇧⌘ extends the selection) instead
        // of jumping around the grid — in Recently Deleted they walk those
        // tables' selection instead of opening anything.
        if cmd {
            match &ev.key {
                Key::Up => {
                    self.move_table(-1, shift, tx);
                    return true;
                }
                Key::Down => {
                    self.move_table(1, shift, tx);
                    return true;
                }
                _ => {}
            }
        }
        if let Some(step) = grid::arrow(&ev.key) {
            if cmd {
                self.jump(step, shift, tx);
            } else {
                self.go(step, shift, tx);
            }
            return true;
        }
        let page = ((self.viewport[3] - grid::HEAD_H) / grid::ROW_H).max(2.0) as i32 - 1;
        match &ev.key {
            Key::Text(t) if !cmd && !ev.mods.ctrl && !t.chars().any(char::is_control) => {
                self.begin_edit(Place::Cell, Some(t), tx);
            }
            Key::Enter | Key::Function(2) => self.begin_edit(Place::Cell, None, tx),
            Key::Tab => self.next_col(shift, tx),
            // With a sidebar selection, ⌫ deletes those tables (to Recently
            // Deleted, or purges them there); with none, it clears cells.
            Key::Backspace | Key::Delete if !self.selected_tables.is_empty() => {
                self.delete_selected(tx);
            }
            Key::Backspace | Key::Delete => return self.command("clear", tx),
            Key::PageDown => self.go((0, page), shift, tx),
            Key::PageUp => self.go((0, -page), shift, tx),
            Key::Home => self.go((-(crate::engine::refs::MAX_COLS as i32), 0), shift, tx),
            Key::Escape if self.popover.is_some() => self.popover = None,
            Key::Escape if !self.selected_tables.is_empty() => self.clear_table_selection(),
            Key::Escape if self.showing_deleted => self.showing_deleted = false,
            Key::Escape => self.clip = None,
            _ => return false,
        }
        true
    }

    /// Runs a named command. Menus, keys and the toolbar all come here.
    pub fn command(&mut self, id: &str, tx: &mut Tx) -> bool {
        self.popover = None;
        // These leave a cell being edited as it is.
        match id {
            "print" => {
                self.popover = Some(Popover::Print);
                return true;
            }
            "filter-toggle" => {
                self.toggle_filter_mode(tx);
                return true;
            }
            "filter-value" => {
                self.filter_by_selected(tx);
                return true;
            }
            "filter-clear" => {
                self.clear_filter(tx);
                return true;
            }
            "zoom-in" => {
                self.zoom_in();
                return true;
            }
            "zoom-out" => {
                self.zoom_out();
                return true;
            }
            "zoom-reset" => {
                self.set_zoom(1.0);
                return true;
            }
            "find" => {
                self.toggle_find(tx);
                return true;
            }
            "find-next" | "find-prev" => {
                if self.popover != Some(Popover::Find) {
                    self.popover = Some(Popover::Find);
                }
                self.find_step(id == "find-next", tx);
                return true;
            }
            "settings" => {
                crate::settings::open(self, tx);
                return true;
            }
            "sidebar" => {
                self.sidebar = !self.sidebar;
                return true;
            }
            "deleted" => {
                self.swipe.close();
                self.sidebar = true;
                self.clear_table_selection();
                self.showing_deleted = !self.showing_deleted && !self.deleted.is_empty();
                return true;
            }
            #[cfg(unix)]
            "agents" => {
                // The panel opens from the sidebar.
                self.sidebar = true;
                self.connect.look();
                self.popover = Some(Popover::Agents);
                return true;
            }
            "sum" | "average" | "count" | "min" | "max" if self.editing.is_none() => {
                self.total(id, tx);
                return true;
            }
            _ => self.commit(tx),
        }
        let r = self.sel().rect();
        let rows = |at, count| Splice {
            cols: false,
            at,
            count,
        };
        let cols = |at, count| Splice {
            cols: true,
            at,
            count,
        };
        let (w, h) = (i64::from(r.cols()), i64::from(r.rows()));
        match id {
            "new" => self.new_doc("", Default::default(), tx),
            "undo" | "redo" => self.undo(tx, id == "redo"),
            "copy" | "cut" => self.copy(id == "cut", tx),
            "paste" => tx.request_paste(),
            "clear" => self.change(tx, |s| s.clear(r)),
            "clear-style" => self.change(tx, |s| s.restyle(r, |st| *st = Style::default())),
            "select-all" => {
                let last = Pos::new(self.sheet().cols() - 1, self.sheet().rows() - 1);
                self.select(Pos::new(0, 0), last);
            }
            "bold" => {
                let on = !self.style().bold;
                self.restyle(tx, move |st| st.bold = on);
            }
            "italic" => {
                let on = !self.style().italic;
                self.restyle(tx, move |st| st.italic = on);
            }
            "left" => self.align(HAlign::Left, tx),
            "center" => self.align(HAlign::Center, tx),
            "right" => self.align(HAlign::Right, tx),
            "auto" => self.format(Format::Auto, tx),
            "number" => self.format(Format::Number, tx),
            "currency" => self.format(Format::Currency, tx),
            "percent" => self.format(Format::Percent, tx),
            "date" => self.format(Format::Date, tx),
            "date-short" => self.format(Format::DateShort, tx),
            "date-long" => self.format(Format::DateLong, tx),
            "date-iso" => self.format(Format::DateIso, tx),
            "time" => self.format(Format::Time, tx),
            "datetime" => self.format(Format::DateTime, tx),
            "text" => self.format(Format::Text, tx),
            "more-decimals" => self.decimals(1, tx),
            "fewer-decimals" => self.decimals(-1, tx),
            "row-above" => self.change(tx, |s| s.splice(rows(r.min.row, h))),
            "row-below" => self.change(tx, |s| s.splice(rows(r.max.row + 1, h))),
            "col-left" => self.change(tx, |s| s.splice(cols(r.min.col, w))),
            "col-right" => self.change(tx, |s| s.splice(cols(r.max.col + 1, w))),
            "delete-rows" => {
                self.change(tx, |s| s.splice(rows(r.min.row, -h)));
                let active = self.sel().active;
                self.select(
                    Pos::new(active.col, r.min.row),
                    Pos::new(active.col, r.min.row),
                );
            }
            "delete-cols" => {
                self.change(tx, |s| s.splice(cols(r.min.col, -w)));
                let active = self.sel().active;
                self.select(
                    Pos::new(r.min.col, active.row),
                    Pos::new(r.min.col, active.row),
                );
            }
            "save" => self.explicit_save(tx),
            "today" => self.stamp(false, tx),
            "now" => self.stamp(true, tx),
            "copy-above" => self.copy_above(tx),
            "sort-up" | "sort-down" => self.sort(self.sel().active.col, id == "sort-down", tx),
            "header" => self.change(tx, |s| s.header = !s.header),
            "fill-down" => self.fill_edge(true, tx),
            "fill-right" => self.fill_edge(false, tx),
            "copy-csv" => tx.copy(self.csv()),
            #[cfg(not(target_arch = "wasm32"))]
            "import" => self.import(tx),
            #[cfg(not(target_arch = "wasm32"))]
            "export" => self.export(tx),
            #[cfg(not(target_arch = "wasm32"))]
            "folder" => self.pick_place(id, tx),
            "duplicate" => {
                let id = self.doc().id.clone();
                self.duplicate_doc(&id, tx);
            }
            "delete" => {
                let id = self.doc().id.clone();
                self.delete_doc(&id, tx);
            }
            _ => match id.split_once(':').map(|(way, col)| (way, col.parse())) {
                Some((way @ ("sort-up" | "sort-down"), Ok(col))) => {
                    self.sort(col, way == "sort-down", tx);
                }
                _ => return false,
            },
        }
        true
    }

    /// The active cell's style, which the toolbar shows.
    pub fn style(&self) -> Style {
        self.sheet().style(self.sel().active)
    }

    /// The active cell's format, including one a formula took from its inputs.
    pub fn shown_format(&self) -> Format {
        self.calc
            .values()
            .get(&self.sel().active)
            .map_or(self.style().format, |c| c.format)
    }

    pub fn restyle(&mut self, tx: &mut Tx, f: impl Fn(&mut Style)) {
        let r = self.sel().rect();
        self.change(tx, |s| s.restyle(r, f));
    }

    fn align(&mut self, a: HAlign, tx: &mut Tx) {
        let next = (self.style().align != Some(a)).then_some(a);
        self.restyle(tx, move |st| st.align = next);
    }

    fn format(&mut self, format: Format, tx: &mut Tx) {
        self.restyle(tx, move |st| {
            st.format = format;
            st.decimals = None;
        });
    }

    pub fn tint(&mut self, fill: bool, tint: Option<Tint>, tx: &mut Tx) {
        self.commit(tx);
        self.restyle(tx, move |st| {
            if fill {
                st.fill = tint
            } else {
                st.color = tint
            }
        });
        self.popover = None;
    }

    fn decimals(&mut self, by: i8, tx: &mut Tx) {
        // Step from what the active cell shows now.
        let shown = self.calc.display(self.sheet(), self.sel().active);
        let places = shown
            .split_once('.')
            .map_or(0, |(_, f)| f.bytes().take_while(u8::is_ascii_digit).count());
        let next = (places as i8 + by).clamp(0, 10) as u8;
        self.restyle(tx, move |st| st.decimals = Some(next));
    }

    /// Sorts the selected rows by one of their columns, or the rows around a single cell.
    fn sort(&mut self, col: u32, descending: bool, tx: &mut Tx) {
        let sel = self.sel();
        let r = self.sheet().trim(sel.rect());
        let region = if r.rows() > 1 && r.cols() > 1 {
            self.sheet().sort_within(r)
        } else {
            self.sheet().sort_region(Pos::new(col, sel.active.row))
        };
        if let Some(region) = region {
            let filtered = !self.doc().filters.is_empty();
            let values = self.calc.values().clone();
            self.change(tx, |s| s.sort(region, col, descending, &values));
            // Sorting cleared the hidden rows; criteria re-apply over the
            // new order so the filter the person sees is the one they set.
            if filtered {
                self.apply_filters();
            }
        }
    }

    /// Sorts the whole used range by one column (the filter dropdown's
    /// sort rows), header row pinned.
    pub fn sort_column(&mut self, col: u32, descending: bool, tx: &mut Tx) {
        let sheet = self.sheet();
        let first = if sheet.header { 1 } else { 0 };
        let used = sheet.used();
        if used.0 == 0 || used.1 <= first {
            return;
        }
        let region = Rect::new(Pos::new(0, first), Pos::new(used.0 - 1, used.1 - 1));
        let filtered = !self.doc().filters.is_empty();
        let values = self.calc.values().clone();
        self.change(tx, |s| s.sort(region, col, descending, &values));
        if filtered {
            self.apply_filters();
        }
    }

    /// ⌃−: whole rows/columns selected delete outright; a partial
    /// selection opens the shift-cells picker.
    fn delete_keys(&mut self, tx: &mut Tx) {
        let r = self.sel().rect();
        let sheet = self.sheet();
        if r.min.col == 0 && r.max.col + 1 >= sheet.cols() {
            self.change(tx, |s| {
                s.splice(Splice {
                    cols: false,
                    at: r.min.row,
                    count: -(r.rows() as i64),
                });
            });
        } else if r.min.row == 0 && r.max.row + 1 >= sheet.rows() {
            self.change(tx, |s| {
                s.splice(Splice {
                    cols: true,
                    at: r.min.col,
                    count: -(r.cols() as i64),
                });
            });
        } else {
            self.open_shift_picker(true);
        }
    }

    /// ⌃+: whole rows/columns selected insert above/before; a partial
    /// selection opens the shift-cells picker.
    fn insert_keys(&mut self, tx: &mut Tx) {
        let r = self.sel().rect();
        let sheet = self.sheet();
        if r.min.col == 0 && r.max.col + 1 >= sheet.cols() {
            self.change(tx, |s| {
                s.splice(Splice {
                    cols: false,
                    at: r.min.row,
                    count: r.rows() as i64,
                });
            });
        } else if r.min.row == 0 && r.max.row + 1 >= sheet.rows() {
            self.change(tx, |s| {
                s.splice(Splice {
                    cols: true,
                    at: r.min.col,
                    count: r.cols() as i64,
                });
            });
        } else {
            self.open_shift_picker(false);
        }
    }

    /// Copies the selection's first row or column over the rest of it, or into a single cell from
    /// its neighbour.
    fn fill_edge(&mut self, down: bool, tx: &mut Tx) {
        let r = self.sel().rect();
        let (src, dst) = if down {
            let top = if r.rows() == 1 {
                r.min.row.saturating_sub(1)
            } else {
                r.min.row
            };
            let row = |a, b| Rect::new(Pos::new(r.min.col, a), Pos::new(r.max.col, b));
            (row(top, top), row(top, r.max.row))
        } else {
            let left = if r.cols() == 1 {
                r.min.col.saturating_sub(1)
            } else {
                r.min.col
            };
            let col = |a, b| Rect::new(Pos::new(a, r.min.row), Pos::new(b, r.max.row));
            (col(left, left), col(left, r.max.col))
        };
        self.change(tx, |s| s.fill(src, dst));
    }

    /// Stamps today (⌘;) or the current date and time (⌘⇧;) into the active cell.
    fn stamp(&mut self, with_time: bool, tx: &mut Tx) {
        let at = self.sel().active;
        let serial = if with_time {
            crate::app::now_serial()
        } else {
            crate::app::today_serial()
        };
        self.change(tx, |s| {
            let mut cell = s.cell(at).cloned().unwrap_or_default();
            cell.input = crate::engine::value::general(serial, 15).into();
            cell.style.format = Format::Date;
            s.put(at, cell);
        });
    }

    /// Copies the cell above into the active one (⌘'), shifting a formula's
    /// references down one row, as filling down one cell would.
    fn copy_above(&mut self, tx: &mut Tx) {
        let at = self.sel().active;
        if at.row == 0 {
            return;
        }
        let above = Pos::new(at.col, at.row - 1);
        let Some(cell) = self.sheet().cell(above).cloned() else {
            return;
        };
        let input = if cell.is_formula() {
            crate::engine::parse::shift_input(&cell.input, 0, 1)
        } else {
            cell.input.to_string()
        };
        self.change(tx, |s| s.enter(at, &input));
    }

    /// Totals the selection beneath it, or starts a total of the numbers above the active cell.
    fn total(&mut self, id: &str, tx: &mut Tx) {
        let name = id.to_uppercase();
        let r = self.sheet().trim(self.sel().rect());
        let numbers = self.calc.summary(r).numbers;
        if !r.is_single() && numbers > 0 {
            let row = r.max.row + 1;
            let cols: Vec<u32> = (r.min.col..=r.max.col)
                .filter(|c| {
                    self.calc
                        .summary(Rect::new(Pos::new(*c, r.min.row), Pos::new(*c, r.max.row)))
                        .numbers
                        > 0
                })
                .collect();
            self.change(tx, |s| {
                for col in &cols {
                    let above = Rect::new(Pos::new(*col, r.min.row), Pos::new(*col, r.max.row));
                    s.enter(Pos::new(*col, row), &format!("={name}({above})"));
                }
            });
            let to = Pos::new(cols[0], row);
            self.select(to, to);
            grid::reveal(self, to, tx);
            return;
        }
        let at = self.sel().active;
        let number = |row: u32| matches!(self.calc.value(Pos::new(at.col, row)), Value::Num(_));
        let mut top = at.row;
        while top > 0 && number(top - 1) {
            top -= 1;
        }
        if top < at.row {
            let above = Rect::new(Pos::new(at.col, top), Pos::new(at.col, at.row - 1));
            self.begin_edit(Place::Cell, Some(&format!("={name}({above})")), tx);
        } else {
            self.begin_edit(Place::Cell, Some(&format!("={name}(")), tx);
        }
    }

    fn copy(&mut self, cut: bool, tx: &mut Tx) {
        let rect = self.sheet().trim(self.sel().rect());
        let rows = (rect.min.row..=rect.max.row).map(|r| {
            (rect.min.col..=rect.max.col)
                .map(|c| self.calc.display(self.sheet(), Pos::new(c, r)))
                .collect()
        });
        let text = delimited::write(rows, '\t');
        let cells = rect
            .iter()
            .map(|p| self.sheet().cell(p).cloned().unwrap_or_default())
            .collect();
        tx.copy(text.clone());
        self.clip = Some(Clip {
            text,
            doc: self.doc().id.clone(),
            rect,
            cells,
            cut,
        });
    }

    pub fn paste(&mut self, text: &str, tx: &mut Tx) {
        self.commit(tx);
        let at = self.sel().rect();
        // Line endings may come back changed from the system clipboard.
        let same = |a: &str, b: &str| {
            a.replace("\r\n", "\n").trim_end_matches('\n') == b.trim_end_matches('\n')
        };
        let clip = self.clip.take().filter(|c| same(text, &c.text));
        // A copy pastes again and again; a cut moves its cells once.
        self.clip = clip.clone().filter(|c| !c.cut);
        let landed = if let Some(c) = clip {
            let (w, h) = (c.rect.cols(), c.rect.rows());
            // A copy repeats to fill a selection that is a multiple of its size.
            let dst = self.sheet().trim(at);
            let tiles = !c.cut && dst.cols().is_multiple_of(w) && dst.rows().is_multiple_of(h);
            let max = if tiles {
                dst.max
            } else {
                Pos::new(at.min.col + w - 1, at.min.row + h - 1)
            };
            let dst = Rect::new(at.min, max);
            let (cells, cut, src) = (c.cells, c.cut && c.doc == self.doc().id, c.rect);
            self.change(tx, |s| {
                if cut {
                    for p in src.iter() {
                        s.put(p, Cell::default());
                    }
                }
                for p in dst.iter() {
                    let (dc, dr) = ((p.col - dst.min.col) % w, (p.row - dst.min.row) % h);
                    let mut cell = cells[(dr * w + dc) as usize].clone();
                    if cell.is_formula() && !cut {
                        let (dcol, drow) = (
                            i64::from(p.col) - i64::from(src.min.col + dc),
                            i64::from(p.row) - i64::from(src.min.row + dr),
                        );
                        cell.input =
                            crate::engine::parse::shift_input(&cell.input, dcol, drow).into();
                    }
                    s.put(p, cell);
                }
            });
            dst
        } else {
            let rows = delimited::read(text, '\t');
            let w = rows.iter().map(Vec::len).max().unwrap_or(1) as u32;
            // One copied value fills the whole selection.
            let single = rows.len() == 1 && w == 1;
            let dst = if single {
                self.sheet().trim(at)
            } else {
                Rect::new(
                    at.min,
                    Pos::new(at.min.col + w - 1, at.min.row + rows.len() as u32 - 1),
                )
            };
            self.change(tx, |s| {
                if single {
                    dst.iter().for_each(|p| s.enter(p, &rows[0][0]));
                    return;
                }
                for (r, row) in rows.iter().enumerate() {
                    for (c, input) in row.iter().enumerate() {
                        s.enter(
                            Pos::new(dst.min.col + c as u32, dst.min.row + r as u32),
                            input,
                        );
                    }
                }
            });
            dst
        };
        self.select(landed.min, landed.max);
    }

    /// The table as shown, for other spreadsheets.
    fn csv(&self) -> String {
        let (cols, rows) = self.sheet().used();
        let row = |r| {
            (0..cols)
                .map(|c| self.calc.display(self.sheet(), Pos::new(c, r)))
                .collect()
        };
        delimited::write((0..rows).map(row), ',')
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn import(&mut self, tx: &mut Tx) {
        let options = rune::FileDialogOptions {
            title: "Open".into(),
            filters: vec![(
                "Tables".into(),
                vec![
                    "csv".into(),
                    "tsv".into(),
                    "txt".into(),
                    "xlsx".into(),
                    "xlsm".into(),
                    "xlsb".into(),
                    "xls".into(),
                    "ods".into(),
                ],
            )],
            ..Default::default()
        };
        tx.open_file(options, |s: &mut Self, picked, tx| {
            let Ok(Some(path)) = picked else { return };
            s.open_path(&path, tx);
        });
    }

    /// Opens one file — from the Open dialog, from Finder (Open With, double-click,
    /// Dock icon, cold launch) — as new table(s): a delimited file is one table,
    /// a workbook is one table per worksheet.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open_path(&mut self, path: &std::path::Path, tx: &mut Tx) {
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase());
        match ext.as_deref() {
            Some("csv" | "tsv" | "txt") => self.open_delimited(path, tx),
            _ => self.open_workbook(path, tx),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn open_delimited(&mut self, path: &std::path::Path, tx: &mut Tx) {
        let Ok(bytes) = std::fs::read(path) else {
            tx.announce(
                format!("Couldn’t open {}.", file_name(path)),
                rune::LiveRegion::Assertive,
            );
            return;
        };
        let text = delimited::decode(&bytes);
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase());
        let sep = match ext.as_deref() {
            // A .tsv is tab-separated by name; .csv defaults to commas but
            // follows Excel to semicolons where the comma is decimal.
            Some("tsv") => '\t',
            _ => delimited::sniff(
                &text,
                if ext.as_deref() == Some("csv") {
                    ','
                } else {
                    '\t'
                },
            ),
        };
        let mut sheet = crate::engine::Sheet::default();
        for (r, row) in delimited::read(&text, sep).iter().enumerate() {
            for (c, input) in row.iter().enumerate().filter(|(_, i)| !i.is_empty()) {
                sheet.enter(Pos::new(c as u32, r as u32), input);
            }
        }
        sheet.header = true;
        self.new_doc(&file_stem(path), sheet, tx);
        // Opening a file persists nothing until ⌘S (see `explicit_save`).
        self.doc_mut().unsaved_import = true;
    }

    /// Opens a workbook off the main thread, then adds its sheets as tables.
    /// Without a running window to report back to (cold launch, tests) it reads
    /// here instead.
    #[cfg(all(not(target_arch = "wasm32"), feature = "workbooks"))]
    fn open_workbook(&mut self, path: &std::path::Path, tx: &mut Tx) {
        let Some(handle) = self.handle.clone() else {
            return self.open_workbook_now(path, tx);
        };
        let stem = file_stem(path);
        tx.announce(format!("Opening {stem}…"), rune::LiveRegion::Assertive);
        let path = path.to_path_buf();
        let work_path = path.clone();
        let opened = rune::task::spawn("open workbook", move || {
            let result = crate::engine::workbook::read_imported(&work_path);
            handle.update(move |s, tx| match result {
                Ok((sheets, clipped)) => add_workbook(s, &stem, sheets, clipped, tx),
                Err(why) => tx.announce(why, rune::LiveRegion::Assertive),
            });
        });
        if opened.is_err() {
            // The pool would not take it; reading here keeps the file opening.
            let stem = file_stem(path.as_path());
            match crate::engine::workbook::read_imported(&path) {
                Ok((sheets, clipped)) => add_workbook(self, &stem, sheets, clipped, tx),
                Err(why) => tx.announce(why, rune::LiveRegion::Assertive),
            }
        }
    }

    #[cfg(all(not(target_arch = "wasm32"), feature = "workbooks"))]
    fn open_workbook_now(&mut self, path: &std::path::Path, tx: &mut Tx) {
        let stem = file_stem(path);
        match crate::engine::workbook::read(path) {
            Ok(book) => {
                let docs: Vec<(String, crate::engine::Sheet)> = book
                    .sheets
                    .into_iter()
                    .map(|(name, sheet)| (format!("{stem} – {name}"), sheet))
                    .collect();
                add_docs(self, docs, Some(stem), book.clipped, tx);
            }
            Err(why) => tx.announce(why, rune::LiveRegion::Assertive),
        }
    }

    #[cfg(all(not(target_arch = "wasm32"), not(feature = "workbooks")))]
    fn open_workbook(&mut self, _path: &std::path::Path, tx: &mut Tx) {
        tx.announce(
            "Opening Excel files is not included in this build.",
            rune::LiveRegion::Assertive,
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn export(&mut self, tx: &mut Tx) {
        let name = if self.doc().title.is_empty() {
            "Untitled"
        } else {
            &self.doc().title
        };
        let options = rune::FileDialogOptions {
            title: "Export CSV".into(),
            file_name: Some(format!("{}.csv", name.replace(['/', ':'], "-"))),
            ..Default::default()
        };
        let csv = self.csv();
        tx.save_file(options, move |_: &mut Self, picked, tx| {
            if let Ok(Some(path)) = picked
                && let Err(e) = std::fs::write(&path, csv)
            {
                tx.announce(format!("Couldn’t export: {e}"), rune::LiveRegion::Assertive);
            }
        });
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn file_name(path: &std::path::Path) -> String {
    path.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

#[cfg(not(target_arch = "wasm32"))]
fn file_stem(path: &std::path::Path) -> String {
    path.file_stem()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

/// Adds a workbook's worksheets as tables named `Book – Sheet`, and opens the first.
#[cfg(all(not(target_arch = "wasm32"), feature = "workbooks"))]
fn add_workbook(
    app: &mut App,
    stem: &str,
    sheets: crate::engine::workbook::ImportedSheets,
    clipped: bool,
    tx: &mut Tx,
) {
    let docs: Vec<(String, crate::engine::Sheet)> = sheets
        .into_iter()
        .map(|(name, cells)| {
            (
                format!("{stem} – {name}"),
                crate::engine::workbook::sheet_from(&cells),
            )
        })
        .collect();
    add_docs(app, docs, Some(stem.to_string()), clipped, tx);
}

/// Adds imported tables, opens the first, and says when anything was clipped.
#[cfg(all(not(target_arch = "wasm32"), feature = "workbooks"))]
fn add_docs(
    app: &mut App,
    docs: Vec<(String, crate::engine::Sheet)>,
    group: Option<String>,
    clipped: bool,
    tx: &mut Tx,
) {
    use crate::engine::refs::{MAX_COLS, MAX_ROWS};
    app.new_docs(docs, group, tx);
    if clipped {
        tx.announce(
            format!(
                "Only the first {MAX_ROWS} rows and {MAX_COLS} columns of each sheet were imported."
            ),
            rune::LiveRegion::Assertive,
        );
    }
}

/// Adds `(id, title)` pairs to a menu, with a separator at each empty id.
fn add(menu: PopupMenu, items: &[(&str, &str)]) -> PopupMenu {
    items.iter().fold(menu, |m, (id, title)| {
        if id.is_empty() {
            m.separator()
        } else {
            m.item(PopupItem::new(*id, *title))
        }
    })
}

/// Adds the sort commands, which ask for the column when several are selected.
fn add_sorts(menu: PopupMenu, app: &App) -> PopupMenu {
    let sheet = app.sheet();
    let r = sheet.trim(app.sel().rect());
    let ways = [
        ("sort-up", "Sort Ascending"),
        ("sort-down", "Sort Descending"),
    ];
    if r.cols() == 1 {
        return add(menu, &ways);
    }
    ways.into_iter().fold(menu, |m, (id, title)| {
        let columns = (r.min.col..=r.max.col).map(|c| {
            let heading = Pos::new(c, 0);
            let mut name = format!("Column {}", col_name(c));
            if sheet.header && !sheet.input(heading).is_empty() {
                name = format!("{name} ({})", app.calc.display(sheet, heading));
            }
            PopupItem::new(format!("{id}:{c}"), name)
        });
        m.submenu(format!("{title} By"), PopupMenu::new().items(columns))
    })
}

pub fn cell_menu(app: &App) -> PopupMenu {
    let r = app.sel().rect();
    let rows = if r.rows() == 1 {
        "Delete Row".into()
    } else {
        format!("Delete {} Rows", r.rows())
    };
    let cols = if r.cols() == 1 {
        "Delete Column".into()
    } else {
        format!("Delete {} Columns", r.cols())
    };
    let m = add(
        PopupMenu::new(),
        &[
            ("cut", "Cut"),
            ("copy", "Copy"),
            ("paste", "Paste"),
            ("", ""),
            ("row-above", "Insert Row Above"),
            ("row-below", "Insert Row Below"),
            ("col-left", "Insert Column Before"),
            ("col-right", "Insert Column After"),
            ("", ""),
        ],
    );
    let m = add(
        add_sorts(m, app),
        &[("", ""), ("filter-value", "Filter by Selected Value")],
    );
    let m = if app.doc().filter_mode {
        m.item(PopupItem::new("filter-clear", "Clear Filter"))
    } else {
        m
    };
    add(
        m,
        &[
            ("", ""),
            ("clear", "Clear Contents"),
            ("clear-style", "Clear Formatting"),
            ("delete-rows", &rows),
            ("delete-cols", &cols),
        ],
    )
}

pub fn format_menu(app: &App) -> PopupMenu {
    let now = app.shown_format();
    let item = |id: &str, title: &str, f: Format| PopupItem::new(id, title).checked(now == f);
    PopupMenu::new()
        .item(item("auto", "Automatic", Format::Auto))
        .item(item("number", "Number", Format::Number))
        .item(item("currency", "Currency", Format::Currency))
        .item(item("percent", "Percent", Format::Percent))
        .item(item("date", "Date", Format::Date))
        .item(item("date-short", "Short Date", Format::DateShort))
        .item(item("date-long", "Long Date", Format::DateLong))
        .item(item("date-iso", "ISO Date", Format::DateIso))
        .item(item("time", "Time", Format::Time))
        .item(item("datetime", "Date & Time", Format::DateTime))
        .item(item("text", "Plain Text", Format::Text))
        .separator()
        .item(PopupItem::new("more-decimals", "More Decimals"))
        .item(PopupItem::new("fewer-decimals", "Fewer Decimals"))
}

pub fn total_menu() -> PopupMenu {
    add(
        PopupMenu::new(),
        &[
            ("sum", "Sum"),
            ("average", "Average"),
            ("count", "Count"),
            ("min", "Minimum"),
            ("max", "Maximum"),
        ],
    )
}

pub fn more_menu(app: &App) -> PopupMenu {
    let m = PopupMenu::new()
        .item(PopupItem::new("header", "Keep First Row in View").checked(app.sheet().header))
        .separator();
    let m = add_sorts(m, app).separator();
    #[cfg(not(target_arch = "wasm32"))]
    let m = m
        .item(PopupItem::new("import", "Open…"))
        .item(PopupItem::new("export", "Export CSV…"));
    m.item(PopupItem::new("copy-csv", "Copy Table as CSV"))
        .separator()
        .item(PopupItem::new("duplicate", "Duplicate Table"))
        .item(PopupItem::new("delete", "Delete Table").destructive(true))
}
