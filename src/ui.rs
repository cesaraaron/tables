//! The window around the grid: the list of tables, the toolbar, the formula bar, and what floats
//! over them.

use rune::{
    Align, Color, Cx, El, Icon, LocalTime, PointerPress, PopupItem, PopupMenu, ScrollSpec, Shadow,
    Side, Spring, Tx, col, el, icon, row, text, text_input,
};
use rune_kit::{Kit, Menu, MenuMetrics, ScrollBar};

use crate::actions;
use crate::app::{App, Popover, now_ms, now_serial};
use crate::edit::Place;
use crate::engine::{Calc, Cell, Format, HAlign, Pos, Tint, Value, date, value};
use crate::grid;
use crate::store::{self, Doc};
use crate::swipe;
use crate::theme::{PACE, Theme, font, icons, theme};

pub const BAR_H: f32 = 52.0;
const SIDEBAR_W: f32 = 248.0;
const LIST_PAD: f32 = 10.0;
/// How wide a table's row in the list is.
pub const ENTRY_W: f32 = SIDEBAR_W - 2.0 * LIST_PAD;

pub fn view(app: &App, cx: &mut Cx<App>) -> El {
    // Presses in the toolbar leave the keyboard with the grid.
    cx.keyboard_focus_only();
    cx.zoom(app.zoom);
    let dark = app.appearance.dark(cx.system_dark());
    let t = theme(dark);
    let mut kit = Kit::neutral(dark);
    kit.c.bg_accent = t.accent;
    kit.metrics.menu = Some(MenuMetrics {
        padding: 4.0,
        separator_above: 4.0,
        separator_below: 4.0,
        fill: Some(t.panel),
        ..MenuMetrics::kit(&kit)
    });
    let hair = if cx.env().scale >= 1.5 { 0.5 } else { 1.0 };
    let lights = cx.titlebar_inset();

    let main = col()
        .key("main")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .fill(t.bg)
        .child(toolbar(app, &t, if app.sidebar { 0.0 } else { lights }))
        .child(formula_bar(app, &t, hair))
        .child(grid::view(app, &t, &kit, hair));
    let mut root = row()
        .w_full()
        .h_full()
        .fill(t.bg)
        .on_paste(|s: &mut App, text: &str, tx: &mut Tx| s.paste(text, tx));
    if app.sidebar {
        root = root.child(sidebar(app, &t, &kit, hair, lights));
    }
    root = root.child(main);
    if let Some(pill) = summary(app, &t) {
        root = root.child(pill);
    }
    if app.editing.is_some() {
        root = root.children(assist(app, &t));
    }
    if let Some(p) = app.popover {
        root = root.child(
            el().key("popover-scrim")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .hover_passes_below()
                .on_press(|s: &mut App| s.popover = None),
        );
        root = root.child(match p {
            #[cfg(unix)]
            Popover::Agents => agents(app, &t, hair),
            Popover::TextColor | Popover::Fill => palette(app, &t, p),
            Popover::Find => find_panel(app, &t),
            Popover::Print => print_panel(app, &t),
            Popover::Filter(col) => filter_panel(app, &t, col),
            Popover::ShiftDelete => shift_panel(app, &t, true),
            Popover::ShiftInsert => shift_panel(app, &t, false),
        });
    }
    if let Some(req) = &app.menu {
        let mut layer = Vec::new();
        Menu::from_popup_menu(
            "menu",
            req,
            |s: &mut App, picked: Option<&str>, tx: &mut Tx| {
                s.menu = None;
                tx.resolve_popup_menu(picked);
            },
        )
        .build(&kit, &mut layer);
        root = root.children(layer);
    }
    root.time_scale(PACE)
}

fn button(t: &Theme, key: &str, label: &str) -> El {
    el().key(key.to_string())
        .role("button")
        .label(label.to_string())
        .help(label.to_string())
        .focusable(true)
        .h(28.0)
        .min_w(28.0)
        .center()
        .radius(7.0)
        .hover(t.hover)
        .press(t.press)
}

fn icon_button(t: &Theme, key: &str, label: &str, glyph: &'static Icon, on: bool) -> El {
    let b =
        button(t, key, label).child(icon(glyph, 18.0).color(if on { t.accent } else { t.muted }));
    if on { b.fill(on_fill(t)) } else { b }
}

/// The fill of a button that is on, in the toolbar and the sidebar's footer.
fn on_fill(t: &Theme) -> Color {
    t.accent.alpha(0.13)
}

fn command(id: &'static str) -> impl Fn(&mut App, &mut Tx) {
    move |s, tx| {
        s.command(id, tx);
    }
}

fn open_menu(tx: &mut Tx, menu: PopupMenu, anchor: &str) {
    tx.popup_menu(menu, anchor, |s: &mut App, id, tx| {
        if let Some(id) = id {
            s.command(id, tx);
        }
    });
}

// The list of tables

fn sidebar(app: &App, t: &Theme, kit: &Kit, hair: f32, lights: f32) -> El {
    let top = row()
        .w_full()
        .h(BAR_H)
        .items_center()
        .pl(if lights > 0.0 { lights + 8.0 } else { 18.0 })
        .pr(12.0)
        .gap(2.0)
        .window_drag()
        .child(if lights > 0.0 {
            el().grow(1.0)
        } else {
            text("Tables")
                .font(font(15.0, 600.0))
                .color(t.text)
                .grow(1.0)
        })
        .child(
            icon_button(t, "hide-sidebar", "Hide Sidebar", &icons::SIDEBAR, false)
                .on_press(command("sidebar")),
        )
        .child(icon_button(t, "new", "New Table", &icons::COMPOSE, false).on_press(command("new")));

    let query = &app.search.text;
    let mut search = row()
        .mx(12.0)
        .mb(8.0)
        .h(30.0)
        .px(8.0)
        .gap(6.0)
        .items_center()
        .radius(8.0)
        .fill(t.field)
        .child(icon(&icons::SEARCH, 15.0).color(t.muted))
        .child(
            text_input(&app.search, font(13.0, 400.0))
                .key("search")
                .label("Search tables")
                .placeholder("Search", t.muted)
                .single_line()
                .color(t.text)
                .caret(t.accent, t.accent.alpha(0.25))
                .align_y(Align::Center)
                .no_focus_ring()
                .grow(1.0)
                .h_full()
                .on_edit(|s: &mut App| &mut s.search)
                .on_submit(|s: &mut App, tx| {
                    let first = s.listed().next().map(|d| d.id.clone());
                    if let Some(id) = first {
                        s.select_doc(&id, tx);
                    }
                }),
        );
    if !query.is_empty() {
        search = search.child(
            el().key("clear-search")
                .role("button")
                .label("Clear search")
                .size(18.0, 18.0)
                .center()
                .radius(9.0)
                .hover(t.hover)
                .child(icon(&icons::CLOSE, 13.0).color(t.muted))
                .on_press(|s: &mut App| s.search.clear()),
        );
    }

    let open = &app.doc().id;
    let today = today();
    let rows: Vec<El> = if app.showing_deleted {
        let now = now_ms();
        (app.deleted.iter())
            .filter(|g| app.listed().any(|d| d.id == g.doc.id))
            .map(|g| deleted_entry(app, t, &g.doc, store::KEEP_MS - (now - g.at)))
            .collect()
    } else {
        grouped_rows(app, t, today, open)
    };
    let mut list = col()
        .key("list")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(LIST_PAD)
        .pb(12.0)
        .gap(2.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    list = if rows.is_empty() {
        list.child(
            text("No matches")
                .font(font(13.0, 400.0))
                .color(t.muted)
                .align(Align::Center)
                .w_full()
                .mt(24.0),
        )
    } else {
        list.children(rows)
    };

    let mut bottom = row().mx(LIST_PAD).gap(4.0).items_center();
    #[cfg(not(target_arch = "wasm32"))]
    {
        bottom = bottom.child(storage(app, t).grow(1.0).min_w(0.0));
    }
    #[cfg(target_arch = "wasm32")]
    {
        bottom = bottom.child(el().grow(1.0));
    }
    if !app.deleted.is_empty() {
        let on = app.showing_deleted;
        let count = app.deleted.len().to_string();
        // Tinted like the toolbar's buttons that are on.
        let ink = if on { t.accent } else { t.muted };
        let mut deleted = footer_button(
            t,
            "recently-deleted",
            "Recently Deleted",
            &icons::TRASH,
            count,
            ink,
        )
        .help("Recently Deleted")
        .on_press(command("deleted"));
        if on {
            deleted = deleted.checked(true).fill(on_fill(t));
        }
        bottom = bottom.child(deleted);
    }
    #[cfg(unix)]
    let footer = [
        update_button(app, t).map(|b| b.mx(LIST_PAD)),
        agents_button(app, t).map(|b| b.mx(LIST_PAD)),
        selection_pill(app, t),
        Some(bottom),
    ];
    #[cfg(not(unix))]
    let footer = [selection_pill(app, t), Some(bottom)];
    // Spaced so one button's hover never touches the next, and clear of the window's round corner.
    let footer = col()
        .w_full()
        .pt(4.0)
        .pb(10.0)
        .gap(4.0)
        .children(footer.into_iter().flatten());
    row()
        .key("sidebar")
        .w(SIDEBAR_W)
        .h_full()
        .fill(t.sidebar)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .h_full()
                .child(top)
                .child(search)
                .children(app.showing_deleted.then(|| deleted_head(t)))
                .child(list.scroll_bar(kit))
                .child(footer),
        )
        .child(el().w(hair).h_full().fill(t.edge))
}

/// The batch bar that appears while tables are selected in the sidebar:
/// how many, Delete (to Recently Deleted — or, in that list, Recover the
/// selection and purge it), and Done (Esc).
fn selection_pill(app: &App, t: &Theme) -> Option<El> {
    let n = app.selected_tables.len();
    if n == 0 {
        return None;
    }
    let button = |key: &str, label: &str, face: Color, ink: Color, act: fn(&mut App, &mut Tx)| {
        el().key(key.to_string())
            .role("button")
            .label(label.to_string())
            .focusable(true)
            .h(24.0)
            .px(11.0)
            .center()
            .radius(12.0)
            .fill(face)
            .press_scale(0.96)
            .on_press(act)
            .child(text(label).font(font(12.0, 600.0)).color(ink))
    };
    let mut pill = row()
        .key("selection-pill")
        .role("toolbar")
        .label("Selected tables")
        .mx(LIST_PAD)
        .mb(2.0)
        .h(34.0)
        .pl(12.0)
        .pr(6.0)
        .gap(6.0)
        .items_center()
        .radius(17.0)
        .fill(t.panel)
        .border(
            if t.dark { 1.0 } else { 0.5 },
            if t.dark {
                t.edge
            } else {
                Color::srgba(0x0000_001F)
            },
        )
        .shadow(4.0, 14.0, t.shadow)
        .child(
            text(format!("{n} selected"))
                .font(font(12.0, 600.0))
                .color(t.text)
                .grow(1.0)
                .min_w(0.0),
        );
    if app.showing_deleted {
        pill = pill.child(button(
            "recover-selected",
            "Recover",
            t.field,
            t.text,
            |s: &mut App, tx: &mut Tx| s.recover_selected(tx),
        ));
    }
    pill = pill
        .child(button(
            "delete-selected",
            "Delete",
            t.danger,
            Color::srgb(0xFF_FFFF),
            |s: &mut App, tx: &mut Tx| s.delete_selected(tx),
        ))
        .child(button(
            "clear-selection",
            "Done",
            t.field,
            t.text,
            |s: &mut App, _: &mut Tx| s.clear_table_selection(),
        ));
    Some(pill)
}

fn footer_button(
    t: &Theme,
    key: &str,
    label: &str,
    glyph: &'static Icon,
    shown: String,
    ink: Color,
) -> El {
    row()
        .key(key.to_string())
        .role("button")
        .label(label.to_string())
        .focusable(true)
        .h(30.0)
        .px(10.0)
        .gap(6.0)
        .items_center()
        .radius(8.0)
        .hover(t.hover)
        .child(icon(glyph, 15.0).color(ink))
        .child(text(shown).font(font(12.0, 400.0)).color(ink))
}

/// Offers a newer version once there is one.
#[cfg(unix)]
fn update_button(app: &App, t: &Theme) -> Option<El> {
    let version = app.updates.available.as_ref()?;
    let shown = if app.updates.installing {
        "Updating…".into()
    } else {
        format!("Update to {version}")
    };
    Some(
        footer_button(
            t,
            "update",
            &shown,
            &icons::DOWNLOAD,
            shown.clone(),
            t.accent,
        )
        .on_press(|s: &mut App| s.updates.install()),
    )
}

/// Offers to connect the apps with agents found on this Mac. Without one there is nothing to offer.
#[cfg(unix)]
fn agents_button(app: &App, t: &Theme) -> Option<El> {
    let agents = &app.connect.agents;
    let on: Vec<&str> = (agents.iter().filter(|a| a.is_connected()))
        .map(|a| a.kind.name())
        .collect();
    let shown = if on.is_empty() {
        let found: Vec<&str> = agents.iter().map(|a| a.kind.name()).collect();
        format!("Connect {}", found.join(" or "))
    } else {
        format!("{} connected", on.join(" and "))
    };
    (!agents.is_empty()).then(|| {
        footer_button(t, "agents", &shown, &icons::SPARK, shown.clone(), t.muted)
            .on_press(command("agents"))
    })
}

/// Where the tables are kept, and the way to change it.
#[cfg(not(target_arch = "wasm32"))]
fn storage(app: &App, t: &Theme) -> El {
    let place = app.place();
    let glyph = if app.link.dir.is_some() {
        &icons::CLOUD
    } else {
        &icons::LAPTOP
    };
    let mut line = footer_button(t, "storage", "Where tables are kept", glyph, place, t.muted);
    if let Some(trouble) = &app.link.trouble {
        line = line.help(trouble.clone()).child(
            text(trouble.clone())
                .font(font(12.0, 400.0))
                .color(t.danger)
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        );
    }
    line.on_press(|s: &mut App, tx: &mut Tx| {
        tx.popup_menu(s.place_menu(), "storage", |s: &mut App, id, tx| {
            if let Some(id) = id {
                s.pick_place(id, tx);
            }
        });
    })
}

/// The list of tables: sheets imported from one workbook under a header naming
/// their file, indented with a guide line; standalone tables as before. A group
/// takes the place of its most recently edited sheet, so a workbook rises and
/// falls as one piece however its sheets are edited.
fn grouped_rows(app: &App, t: &Theme, today: f64, open: &str) -> Vec<El> {
    use crate::app::SidebarSlot;
    let mut rows = Vec::new();
    for slot in app.sidebar_slots() {
        match slot {
            SidebarSlot::Table(i) => {
                let d = &app.docs[i];
                rows.push(entry(app, t, d, d.id == open, today));
            }
            SidebarSlot::Group(name, kids) => {
                let selected = kids
                    .iter()
                    .filter(|&&i| app.selected_tables.contains(&app.docs[i].id))
                    .count();
                let unsaved = kids.iter().any(|&i| app.docs[i].unsaved_import);
                rows.push(group_header(app, t, &name, selected, kids.len(), unsaved));
                if !app.collapsed_groups.contains(&name) {
                    for i in kids {
                        let d = &app.docs[i];
                        rows.push(kid_row(app, t, d, d.id == open, today));
                    }
                }
            }
        }
    }
    rows
}

/// One workbook in the list: its file name, a fold chevron, how many of its
/// sheets are selected while any are, and a dot while any sheet is an unsaved
/// import. Pressing it folds or unfolds its sheets.
fn group_header(
    app: &App,
    t: &Theme,
    name: &str,
    selected: usize,
    total: usize,
    unsaved: bool,
) -> El {
    let folded = app.collapsed_groups.iter().any(|g| g == name);
    let title = name.to_string();
    let mut header = row()
        .key(format!("group-{name}"))
        .role("button")
        .label(name.to_string())
        .focusable(true)
        .w_full()
        .h(26.0)
        .px(10.0)
        .gap(6.0)
        .items_center()
        .radius(8.0)
        .hover(t.hover)
        .on_press(move |s: &mut App| s.toggle_group(&title))
        .child(
            text(if folded { "▸" } else { "▾" })
                .font(font(10.0, 400.0))
                .color(t.muted)
                .w(12.0)
                .align(Align::Center),
        )
        .child(
            text(name)
                .font(font(12.0, 600.0))
                .color(t.muted)
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        );
    if selected > 0 {
        header = header.child(
            text(format!("{selected} of {total}"))
                .key(format!("group-selected-{name}"))
                .font(font(11.0, 600.0))
                .color(t.accent)
                .pr(4.0),
        );
    }
    if unsaved {
        header = header.child(
            el().key(format!("group-unsaved-{name}"))
                .size(8.0, 8.0)
                .radius(4.0)
                .fill(t.accent)
                .mx(4.0),
        );
    }
    header
}

/// A sheet inside its workbook group: the entry, indented behind a guide line.
fn kid_row(app: &App, t: &Theme, d: &Doc, open: bool, today: f64) -> El {
    row()
        .key(format!("kid-{}", d.id))
        .w_full()
        .ml(12.0)
        .child(el().w(1.0).h_full().fill(t.edge).ml(5.0))
        .child(entry(app, t, d, open, today).grow(1.0).min_w(0.0))
}

/// The fill of the open table's row in the list.
fn selected_fill(t: &Theme) -> Color {
    t.accent.alpha(if t.dark { 0.28 } else { 0.18 })
}

fn entry(app: &App, t: &Theme, d: &Doc, open: bool, today: f64) -> El {
    let shown = if open {
        app.title.text.trim()
    } else {
        d.title.as_str()
    };
    // A grouped sheet lists by its sheet name; the group header carries the file.
    let title = match &d.group {
        Some(group) => shown.strip_prefix(&format!("{group} – ")).unwrap_or(shown),
        None => shown,
    };
    let title = if title.is_empty() { "Untitled" } else { title };
    let (id, menu_id) = (d.id.clone(), d.id.clone());
    let selected = app.selected_tables.contains(&d.id);
    let preview = preview(app, d, open);
    // The title line, with a check while this table is in the sidebar selection.
    let mut title_row = row().w_full().gap(6.0).items_center();
    if selected {
        title_row = title_row.child(
            el().key(format!("selected-{}", d.id))
                .size(16.0, 16.0)
                .radius(8.0)
                .fill(t.accent)
                .center()
                .child(icon(&icons::CHECK, 10.0).color(t.on_accent)),
        );
    }
    title_row = title_row.child(
        text(title)
            .font(font(13.0, 600.0))
            .color(t.text)
            .truncate()
            .grow(1.0)
            .min_w(0.0),
    );
    let e = col()
        .key(format!("table-{}", d.id))
        .role("button")
        .label(format!("{title}, {preview}"))
        .focusable(true)
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(2.0)
        .radius(8.0)
        .on_press(move |s: &mut App, tx: &mut Tx| {
            if s.swipe.is_open(&id) {
                s.swipe.close();
                return;
            }
            // ⌘-click toggles this table in the selection, ⇧-click selects
            // the range from the anchor; a plain click opens it and clears.
            let mods = tx.mods();
            if mods.cmd {
                s.toggle_table(&id);
            } else if mods.shift {
                s.select_range_to(&id);
            } else {
                s.clear_table_selection();
                s.table_anchor = Some(id.clone());
                s.table_cursor = Some(id.clone());
                s.select_doc(&id, tx);
            }
        })
        .on_secondary_press(move |s: &mut App, at: PointerPress, tx: &mut Tx| {
            let id = menu_id.clone();
            // Right-clicking an unselected table selects just it, Finder-style,
            // so the menu acts on the selection it shows.
            if !s.selected_tables.contains(&id) {
                s.selected_tables = vec![id.clone()];
                s.table_anchor = Some(id.clone());
                s.table_cursor = Some(id.clone());
            }
            let many = s.selected_tables.len();
            let menu = if many > 1 {
                PopupMenu::new().item(
                    PopupItem::new("delete-selected", format!("Delete {many} Tables"))
                        .destructive(true),
                )
            } else {
                PopupMenu::new()
                    .item(PopupItem::new("duplicate", "Duplicate"))
                    .separator()
                    .item(PopupItem::new("delete", "Delete").destructive(true))
            };
            tx.popup_menu(menu, at, move |s: &mut App, picked, tx| match picked {
                Some("duplicate") => s.duplicate_doc(&id, tx),
                Some("delete") => s.delete_doc(&id, tx),
                Some("delete-selected") => s.delete_selected(tx),
                _ => {}
            });
        })
        .child(title_row)
        .child(
            row()
                .w_full()
                .gap(6.0)
                .child(
                    text(when(d.modified, today))
                        .font(font(12.0, 400.0))
                        .color(t.text),
                )
                .child(
                    text(preview)
                        .font(font(12.0, 400.0))
                        .color(if open { t.secondary } else { t.muted })
                        .truncate()
                        .grow(1.0),
                ),
        );
    let e = if open {
        e.fill(selected_fill(t))
    } else if selected {
        e.fill(t.accent.alpha(0.16))
    } else {
        e.hover(t.hover)
    };
    // The dot of an import nobody saved yet (⌘S): opening a file
    // persists nothing until then, and quitting discards it.
    let e = if d.unsaved_import {
        row()
            .w_full()
            .items_center()
            .child(e.grow(1.0).min_w(0.0))
            .child(
                el().key(format!("unsaved-{}", d.id))
                    .size(8.0, 8.0)
                    .radius(4.0)
                    .fill(t.accent)
                    .mx(6.0),
            )
    } else {
        e
    };
    swipeable(app, d, e)
}

/// What can be done to a deleted table, from its menu or its swipe.
fn deleted_menu() -> PopupMenu {
    PopupMenu::new()
        .item(PopupItem::new("recover", "Recover"))
        .separator()
        .item(PopupItem::new("purge", "Delete Permanently").destructive(true))
}

fn deleted_pick(s: &mut App, id: &str, picked: Option<&str>, tx: &mut Tx) {
    match picked {
        Some("recover") => s.restore(id, tx),
        Some("purge") => purge_asking(s, id, tx),
        _ => {}
    }
}

/// Deletes a deleted table for good once the person says so, as Notes asks. Where there is no
/// native alert to ask with, as in tests and browsers, it deletes straight away.
fn purge_asking(s: &mut App, id: &str, tx: &mut Tx) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let answer =
            rune::MessageDialog::new("Are you sure you want to delete the table permanently?")
                .detail("You cannot undo this action.")
                .button(rune::MessageButton::default_action("Delete"))
                .button(rune::MessageButton::cancel("Cancel"))
                .try_show();
        if answer.is_supported() && answer.clicked() != Some(0) {
            return;
        }
    }
    s.purge(id, tx);
}

/// Above the deleted tables: what they are, and how long they're kept.
fn deleted_head(t: &Theme) -> El {
    col()
        .w_full()
        .px(2.0 * LIST_PAD)
        .pt(2.0)
        .pb(8.0)
        .gap(2.0)
        .child(
            text("Recently Deleted")
                .font(font(15.0, 600.0))
                .color(t.text),
        )
        .child(
            text("Deleted for good after 30 days.")
                .font(font(12.0, 400.0))
                .color(t.muted)
                .wrap(),
        )
}

/// A deleted table in the list, with how long it has left.
fn deleted_entry(app: &App, t: &Theme, d: &Doc, left_ms: i64) -> El {
    let title = if d.title.is_empty() {
        "Untitled"
    } else {
        d.title.as_str()
    };
    let days = (left_ms.max(0) + 86_399_999) / 86_400_000;
    let left = if days == 1 {
        "1 day left".into()
    } else {
        format!("{days} days left")
    };
    let preview = preview(app, d, false);
    let (id, menu_id, key) = (d.id.clone(), d.id.clone(), format!("table-{}", d.id));
    let selected = app.selected_tables.contains(&d.id);
    // The title line, with a check while this table is in the selection.
    let mut title_row = row().w_full().gap(6.0).items_center();
    if selected {
        title_row = title_row.child(
            el().key(format!("selected-{}", d.id))
                .size(16.0, 16.0)
                .radius(8.0)
                .fill(t.accent)
                .center()
                .child(icon(&icons::CHECK, 10.0).color(t.on_accent)),
        );
    }
    title_row = title_row.child(
        text(title)
            .font(font(13.0, 600.0))
            .color(t.text)
            .truncate()
            .grow(1.0)
            .min_w(0.0),
    );
    let e = col()
        .key(key.clone())
        .role("button")
        .label(format!("{title}, {left}, {preview}"))
        .focusable(true)
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(2.0)
        .radius(8.0)
        .hover(t.hover)
        .on_press(move |s: &mut App, tx: &mut Tx| {
            if s.swipe.is_open(&id) {
                s.swipe.close();
                return;
            }
            let mods = tx.mods();
            if mods.cmd {
                s.toggle_table(&id);
                return;
            }
            if mods.shift {
                s.select_range_to(&id);
                return;
            }
            let id = id.clone();
            tx.popup_menu(
                deleted_menu(),
                key.clone(),
                move |s: &mut App, picked, tx| {
                    deleted_pick(s, &id, picked, tx);
                },
            );
        })
        .on_secondary_press(move |s: &mut App, at: PointerPress, tx: &mut Tx| {
            let id = menu_id.clone();
            if !s.selected_tables.contains(&id) {
                s.selected_tables = vec![id.clone()];
                s.table_anchor = Some(id.clone());
                s.table_cursor = Some(id.clone());
            }
            let many = s.selected_tables.len();
            let menu = if many > 1 {
                PopupMenu::new()
                    .item(PopupItem::new(
                        "recover-selected",
                        format!("Recover {many} Tables"),
                    ))
                    .separator()
                    .item(
                        PopupItem::new(
                            "purge-selected",
                            format!("Delete {many} Tables Permanently"),
                        )
                        .destructive(true),
                    )
            } else {
                deleted_menu()
            };
            tx.popup_menu(menu, at, move |s: &mut App, picked, tx| match picked {
                Some("recover-selected") => s.recover_selected(tx),
                Some("purge-selected") => s.purge_selected(tx),
                other => deleted_pick(s, &id, other, tx),
            });
        })
        .child(title_row)
        .child(
            row()
                .w_full()
                .gap(6.0)
                .child(text(left).font(font(12.0, 400.0)).color(t.text))
                .child(
                    text(preview)
                        .font(font(12.0, 400.0))
                        .color(t.muted)
                        .truncate()
                        .grow(1.0),
                ),
        );
    let e = if selected {
        e.fill(t.accent.alpha(0.16))
    } else {
        e
    };
    swipeable(app, d, e)
}

/// A row in the list with buttons waiting at its right edge, which a swipe to the left uncovers
/// in place, as in Notes. Past them Delete stretches, and in the list of tables a long swipe
/// deletes: the other button dims and the trash slides to Delete's left end to say so.
fn swipeable(app: &App, d: &Doc, row_el: El) -> El {
    let deleted = app.showing_deleted;
    let x = app.swipe.offset(&d.id);
    let shown = app.swipe.is_open(&d.id);
    let armed = app.swipe.is_armed(&d.id);
    let uncovered = (-x).max(0.0);
    let delete_w = (uncovered - swipe::BUTTON_W).max(swipe::BUTTON_W);
    // Delete sits against the right edge, and the other button left of it.
    let button = |name: &str, glyph, face: u32, act: fn(&mut App, &str, &mut Tx)| {
        let id = d.id.clone();
        let (w, from) = match name {
            "Delete" => (delete_w, 0.0),
            _ => (swipe::BUTTON_W, swipe::BUTTON_W),
        };
        // A circle grows and fades in as the row slides off its place.
        let grown = ((uncovered - from - 8.0) / (swipe::BUTTON_W - 16.0)).clamp(0.0, 1.0);
        let pill = w - swipe::BUTTON_W + swipe::CIRCLE;
        let mut face = row()
            .key(format!("{name}-{id}"))
            .role("button")
            .label(name.to_string())
            .help(name.to_string())
            .w(pill)
            .h(swipe::CIRCLE)
            .items_center()
            .radius(swipe::CIRCLE / 2.0)
            .fill(Color::srgb(face))
            .press(Color::srgba(0x0000_0026))
            .scale(grown)
            .opacity(grown)
            .child(icon(glyph, 16.0).color(Color::srgb(0xFF_FFFF)))
            .on_press(move |s: &mut App, tx: &mut Tx| act(s, &id, tx));
        // The glyph sits where it would in a circle at the pill's left end once armed.
        face = face.pl(if armed && from == 0.0 {
            (swipe::CIRCLE - 16.0) / 2.0
        } else {
            (pill - 16.0) / 2.0
        });
        if armed && from > 0.0 {
            face = face.opacity(grown * 0.5);
        }
        row().w(w).h_full().center().child(face)
    };
    let (first, last) = if deleted {
        (
            button("Recover", &icons::RECOVER, 0x00_7AFF, App::restore),
            button("Delete", &icons::TRASH, 0xFF_3B30, purge_asking),
        )
    } else {
        (
            button("Duplicate", &icons::COPY, 0x8E_8E93, App::duplicate_doc),
            button("Delete", &icons::TRASH, 0xFF_3B30, App::delete_doc),
        )
    };
    // The buttons keep their places against the right edge, cut to what the row has uncovered.
    let tray_w = swipe::BUTTON_W + delete_w;
    let tray = row()
        .absolute(uncovered - tray_w, 0.0)
        .w(tray_w)
        .h_full()
        .child(first)
        .child(last);
    let mut buttons = el()
        .absolute(ENTRY_W - uncovered, 0.0)
        .w(uncovered)
        .h_full()
        .clip_soft(0.0)
        .child(tray);
    if !shown {
        buttons = buttons.a11y_hidden();
    }
    let id = d.id.clone();
    el().key(format!("row-of-{}", d.id))
        .w_full()
        .clip_soft(0.0)
        .on_wheel(move |s: &mut App, ev, tx| s.swipe_wheel(&id, !deleted, ev, tx))
        .child(row_el.offset(x, 0.0))
        .child(buttons)
}

/// The first words in a table, under its title in the list.
fn preview(app: &App, d: &Doc, open: bool) -> String {
    let words = grid_words(app, d, open);
    if words.is_empty() {
        "Empty table".into()
    } else {
        words.join(", ")
    }
}

/// What the first cells of column A show, formulas included.
fn grid_words(app: &App, d: &Doc, open: bool) -> Vec<String> {
    let sheet = &d.sheet;
    let first = u32::from(sheet.header);
    let cells: Vec<Pos> = (first..sheet.used().1.min(first + 8))
        .map(|r| Pos::new(0, r))
        .collect();
    // Only the open table has results; another needs its own only when formulas fill column A.
    let own;
    let calc = if open {
        Some(&app.calc)
    } else if cells
        .iter()
        .any(|p| sheet.cell(*p).is_some_and(Cell::is_formula))
    {
        own = {
            let mut c = Calc::default();
            c.run(sheet, now_serial());
            c
        };
        Some(&own)
    } else {
        None
    };
    cells
        .into_iter()
        .map(|p| calc.map_or_else(|| sheet.input(p).to_string(), |c| c.display(sheet, p)))
        .filter(|s| !s.trim().is_empty())
        .take(3)
        .collect()
}

fn local_serial(ms: i64) -> f64 {
    let l = LocalTime::at(ms);
    date::serial(i64::from(l.year), i64::from(l.month), i64::from(l.day))
}

fn today() -> f64 {
    local_serial(now_ms())
}

/// The time today, then Yesterday, the weekday, and the date, as Notes dates its list.
fn when(ms: i64, today: f64) -> String {
    let day = local_serial(ms);
    match (today - day) as i64 {
        ..=0 => {
            let l = LocalTime::at(ms);
            format!(
                "{}:{:02} {}",
                (l.hour + 11) % 12 + 1,
                l.minute,
                if l.hour < 12 { "AM" } else { "PM" }
            )
        }
        1 => "Yesterday".into(),
        2..=6 => date::pattern(day, "dddd").unwrap_or_default(),
        _ => date::pattern(day, "m/d/yy").unwrap_or_default(),
    }
}

// The toolbar

fn toolbar(app: &App, t: &Theme, lights: f32) -> El {
    let style = app.style();
    let computed = app.calc.values().get(&app.sel().active);
    let align = style.align.or(computed.map(|c| match c.value {
        Value::Num(_) => HAlign::Right,
        Value::Bool(_) | Value::Err(_) => HAlign::Center,
        _ => HAlign::Left,
    }));
    let mut left = row().grow(1.0).min_w(0.0).items_center().gap(8.0);
    if !app.sidebar {
        left = left.child(
            icon_button(t, "show-sidebar", "Show Sidebar", &icons::SIDEBAR, false)
                .on_press(command("sidebar")),
        );
    }
    // The title hugs the name, as Contacts does, so the empty toolbar beside it drags the window.
    // A field fit to its text leaves no room for the caret after the last letter and scrolls
    // the name aside to make some, so a hidden copy of the name, or of the placeholder when
    // it's empty, one caret wider, sets the width instead.
    let shown_title = if app.title.text.is_empty() {
        "Untitled"
    } else {
        app.title.text.as_str()
    };
    let title_width = text(shown_title)
        .font(font(15.0, 600.0))
        .truncate()
        .color(Color::TRANSPARENT)
        .pl(6.0)
        .pr(6.0 + 2.0)
        .h(0.0)
        .a11y_hidden();
    // When the tools need the room, the name gives way to them, as a Mac window's title does:
    // out of editing, a copy cut short with "…" covers the field, whose own text can only clip.
    let editing = app.title.focused;
    let ink = |c: Color| if editing { c } else { Color::TRANSPARENT };
    let cut_title = (!editing).then(|| {
        text(shown_title)
            .font(font(15.0, 600.0))
            .truncate()
            .color(if app.title.text.is_empty() {
                t.faint
            } else {
                t.text
            })
            .align_y(Align::Center)
            .absolute(0.0, 0.0)
            .w_full()
            .h(28.0)
            .px(6.0)
            .inert()
            .a11y_hidden()
    });
    left = left.child(
        col()
            .shrink()
            .min_w(0.0)
            .max_w(320.0)
            .child(title_width)
            .child(
                text_input(&app.title, font(15.0, 600.0))
                    .key("title")
                    .label("Table name")
                    .placeholder("Untitled", ink(t.faint))
                    .single_line()
                    .color(ink(t.text))
                    .caret(t.accent, t.accent.alpha(0.25))
                    .align_y(Align::Center)
                    .no_focus_ring()
                    .h(28.0)
                    .px(6.0)
                    .radius(6.0)
                    .hover(t.hover)
                    .w_full()
                    // The click that starts a rename selects the whole name, as in Finder and Pages, so
                    // typing replaces it; once editing, clicks place the caret.
                    .select_all_on_focus(true)
                    .on_input_press(|s: &mut App, _, tx| {
                        if s.title.focused {
                            return false;
                        }
                        tx.focus("title", false);
                        true
                    })
                    .on_edit(|s: &mut App| &mut s.title)
                    .on_submit(|s: &mut App, tx| {
                        s.rename(tx);
                        tx.blur();
                    })
                    .on_focus_change(|s: &mut App, on, tx| {
                        if !on {
                            s.rename(tx);
                        }
                    }),
            )
            .children(cut_title),
    );

    let format_name = match app.shown_format() {
        Format::Auto => "Automatic",
        Format::Number => "Number",
        Format::Currency => "Currency",
        Format::Percent => "Percent",
        Format::Date => "Date",
        Format::DateShort => "Short Date",
        Format::DateLong => "Long Date",
        Format::DateIso => "ISO Date",
        Format::Time => "Time",
        Format::DateTime => "Date & Time",
        Format::Text => "Plain Text",
    };
    let format = button(t, "format", "Number Format")
        .pl(10.0)
        .pr(5.0)
        .gap(2.0)
        .child(text(format_name).font(font(13.0, 500.0)).color(t.muted))
        .child(icon(&icons::CHEVRON, 14.0).color(t.muted))
        .on_press(|s: &mut App, tx: &mut Tx| open_menu(tx, actions::format_menu(s), "format"));
    let align_button = |key: &'static str, label: &str, glyph, a| {
        icon_button(t, key, label, glyph, align == Some(a)).on_press(command(key))
    };
    let swatch_button = |key: &'static str, label: &str, glyph, p: Popover, tint: Color| {
        button(t, key, label)
            .child(
                col()
                    .items_center()
                    .gap(1.0)
                    .child(icon(glyph, 15.0).color(t.muted))
                    .child(el().size(14.0, 3.0).radius(1.5).fill(tint)),
            )
            .on_press(move |s: &mut App| {
                s.popover = (s.popover != Some(p)).then_some(p);
            })
    };
    let gap = || el().w(10.0);
    row()
        .key("toolbar")
        .role("toolbar")
        .label("Formatting")
        .w_full()
        .h(BAR_H)
        .items_center()
        .gap(12.0)
        .pl(if lights > 0.0 { lights + 8.0 } else { 12.0 })
        .pr(12.0)
        .window_drag()
        .child(left)
        .child(
            // These follow the selection, so they change with it rather than after it.
            row()
                .instant_changes()
                .motion(Spring::NONE)
                .items_center()
                .gap(2.0)
                .child(format)
                .child(gap())
                .child(
                    icon_button(t, "bold", "Bold", &icons::BOLD, style.bold)
                        .on_press(command("bold")),
                )
                .child(
                    icon_button(t, "italic", "Italic", &icons::ITALIC, style.italic)
                        .on_press(command("italic")),
                )
                .child(swatch_button(
                    "text-color",
                    "Text Color",
                    &icons::LETTER,
                    Popover::TextColor,
                    style.color.map_or(t.text, |c| t.ink(c)),
                ))
                .child(swatch_button(
                    "fill-color",
                    "Fill Color",
                    &icons::BUCKET,
                    Popover::Fill,
                    style
                        .fill
                        .map_or(t.press, |c| t.fill(c).mix(t.ink(c), 0.35)),
                ))
                .child(gap())
                .child(align_button(
                    "left",
                    "Align Left",
                    &icons::LEFT,
                    HAlign::Left,
                ))
                .child(align_button(
                    "center",
                    "Align Center",
                    &icons::CENTER,
                    HAlign::Center,
                ))
                .child(align_button(
                    "right",
                    "Align Right",
                    &icons::RIGHT,
                    HAlign::Right,
                ))
                .child(gap())
                .child(
                    icon_button(t, "total", "Insert Total", &icons::SUM, false).on_press(
                        |_: &mut App, tx: &mut Tx| open_menu(tx, actions::total_menu(), "total"),
                    ),
                )
                .child(
                    icon_button(
                        t,
                        "find",
                        "Find",
                        &icons::SEARCH,
                        app.popover == Some(Popover::Find),
                    )
                    .on_press(|s: &mut App, tx: &mut Tx| s.toggle_find(tx)),
                )
                .child(
                    icon_button(t, "more", "More", &icons::MORE, false).on_press(
                        |s: &mut App, tx: &mut Tx| open_menu(tx, actions::more_menu(s), "more"),
                    ),
                ),
        )
}

fn formula_bar(app: &App, t: &Theme, hair: f32) -> El {
    let sel = app.sel();
    let r = sel.rect();
    let sheet = app.sheet();
    let name = if r.is_single() {
        sel.active.to_string()
    } else if r.rows() == sheet.rows() && r.cols() == sheet.cols() {
        "All".into()
    } else if r.rows() == sheet.rows() {
        format!(
            "{}:{}",
            crate::engine::col_name(r.min.col),
            crate::engine::col_name(r.max.col)
        )
    } else if r.cols() == sheet.cols() {
        format!("{}:{}", r.min.row + 1, r.max.row + 1)
    } else {
        r.to_string()
    };
    let style = font(13.0, 400.0);
    let editing_here = app.editing.as_ref().is_some_and(|e| e.place == Place::Bar);
    let input = if editing_here {
        text_input(&app.input, style)
            .key(Place::Bar.key())
            .label("Formula")
            .single_line()
            .color(t.text)
            .caret(t.accent, t.accent.alpha(0.25))
            .align_y(Align::Center)
            .no_focus_ring()
            .on_edit(|s: &mut App| &mut s.input)
            .on_input_key(App::edit_key)
    } else {
        let shown = if app.editing.is_some() {
            app.input.text.clone()
        } else {
            sheet.input(sel.active).to_string()
        };
        text(shown)
            .key("bar")
            .label("Formula")
            .color(t.text)
            .font(style)
            .align_y(Align::Center)
            .truncate_fade()
            .cursor(rune::Cursor::Text)
            .on_press(|s: &mut App, tx: &mut Tx| {
                if let Some(e) = &mut s.editing {
                    e.place = Place::Bar;
                    e.fresh = false;
                    tx.focus(Place::Bar.key(), false);
                } else {
                    s.begin_edit(Place::Bar, None, tx);
                }
            })
    };
    let error = match app.calc.values().get(&sel.active).map(|c| &c.value) {
        Some(Value::Err(e)) if app.editing.is_none() => Some(e.explain()),
        _ => None,
    };
    let mut bar = row()
        .w_full()
        .h(32.0)
        .items_center()
        .child(
            text(name)
                .key("cell-name")
                .font(font(12.0, 500.0))
                .color(t.muted)
                .align(Align::Center)
                .align_y(Align::Center)
                .w(76.0)
                .truncate(),
        )
        .child(el().w(hair).h(16.0).fill(t.edge))
        .child(input.grow(1.0).min_w(0.0).h_full().px(10.0));
    if let Some(e) = error {
        bar = bar.child(
            text(e)
                .key("error")
                .font(font(12.0, 400.0))
                .color(t.danger)
                .pr(14.0),
        );
    }
    for (&col, allowed) in &app.doc().filters {
        let joined = allowed.join(", ");
        let shown: String = if joined.chars().count() > 24 {
            format!("{}…", joined.chars().take(24).collect::<String>())
        } else {
            joined
        };
        bar = bar.child(
            row()
                .key(format!("filter-chip-{col}"))
                .gap(4.0)
                .items_center()
                .h(22.0)
                .px(8.0)
                .radius(11.0)
                .fill(t.accent.alpha(0.16))
                .child(
                    text(format!("{}: {}", crate::engine::col_name(col), shown))
                        .font(font(11.0, 500.0))
                        .color(t.text)
                        .truncate()
                        .max_w(180.0),
                )
                .child(
                    el().key(format!("filter-chip-x-{col}"))
                        .role("button")
                        .label("Clear filter on this column")
                        .size(14.0, 14.0)
                        .center()
                        .on_press(move |s: &mut App, tx: &mut Tx| s.clear_filter_column(col, tx))
                        .child(text("✕").font(font(10.0, 400.0)).color(t.muted)),
                ),
        );
    }
    bar = bar.child(
        button(t, "zoom", "Actual Size")
            .mr(6.0)
            .on_press(|s: &mut App, _: &mut Tx| s.set_zoom(1.0))
            .child(
                text(format!("{}%", (app.zoom * 100.0).round() as i32))
                    .font(font(12.0, 500.0))
                    .color(t.muted)
                    .px(4.0),
            ),
    );
    col()
        .w_full()
        .child(el().w_full().h(hair).fill(t.edge))
        .child(bar)
        .child(el().w_full().h(hair).fill(t.edge))
        .instant_changes()
}

// Floating over the window

fn panel(t: &Theme) -> El {
    el().fill(t.panel)
        .radius(10.0)
        .border(
            if t.dark { 1.0 } else { 0.5 },
            if t.dark {
                t.edge
            } else {
                Color::srgba(0x0000_001F)
            },
        )
        .shadow(8.0, 28.0, t.shadow)
}

/// What the selected numbers come to.
fn summary(app: &App, t: &Theme) -> Option<El> {
    let r = app.sel().rect();
    if r.is_single() || app.editing.is_some() {
        return None;
    }
    let s = app.calc.summary(r);
    if s.filled < 2 {
        return None;
    }
    let shown = |n: f64| value::display(&Value::Num(n), s.format, None);
    let mut parts = Vec::new();
    if s.numbers > 1 && !s.format.is_date() {
        parts.push(("Sum", shown(s.sum)));
        let mean = s.sum / s.numbers as f64;
        let mean = if s.format == Format::Auto {
            value::general(value::round_half_up(mean, 2), 12)
        } else {
            shown(mean)
        };
        parts.push(("Average", mean));
    }
    parts.push(("Count", s.filled.to_string()));
    let pairs = parts.into_iter().map(|(name, v)| {
        row()
            .gap(5.0)
            .child(text(name).font(font(12.0, 400.0)).color(t.muted))
            .child(text(v).font(font(12.0, 600.0)).color(t.text))
    });
    Some(
        panel(t)
            .key("summary")
            .role("status")
            .label("Selection totals")
            .anchored(grid::SCROLLER, Side::Bottom, Align::End, -46.0)
            .mr(18.0)
            .h(32.0)
            .px(14.0)
            .gap(16.0)
            .items_center()
            .radius(16.0)
            .inert()
            .children(pairs),
    )
}

/// Function names that finish the word being typed, or the arguments of the one being filled in.
fn assist(app: &App, t: &Theme) -> Option<El> {
    let place = app.editing.as_ref()?.place;
    let anchor = if place == Place::Cell {
        "editor"
    } else {
        Place::Bar.key()
    };
    let options = app.completions();
    if options.is_empty() {
        let f = app.signature()?;
        return Some(
            panel(t)
                .key("signature")
                .anchored(anchor, Side::Bottom, Align::Start, 6.0)
                .inert()
                .px(10.0)
                .py(7.0)
                .radius(8.0)
                .instant_changes()
                .child(text(f.name).font(font(12.0, 600.0)).color(t.text))
                .child(
                    text(format!("({})", f.args))
                        .font(font(12.0, 400.0))
                        .color(t.muted),
                ),
        );
    }
    let pick = app.editing.as_ref()?.pick.min(options.len() - 1);
    let rows = options.into_iter().enumerate().map(|(i, f)| {
        let on = i == pick;
        let (ink, sub) = if on {
            (t.on_accent, t.on_accent.alpha(0.8))
        } else {
            (t.text, t.muted)
        };
        let e = row()
            .key(format!("fn-{}", f.name))
            .role("option")
            .label(f.name)
            .w_full()
            .h(26.0)
            .px(8.0)
            .gap(12.0)
            .items_center()
            .radius(6.0)
            .child(text(f.name).font(font(12.0, 600.0)).color(ink))
            .child(
                text(f.help)
                    .font(font(12.0, 400.0))
                    .color(sub)
                    .truncate()
                    .align(Align::End)
                    .grow(1.0),
            )
            .on_press(move |s: &mut App, tx: &mut Tx| s.complete(f, tx));
        if on {
            e.fill(t.accent)
        } else {
            e.hover(t.hover)
        }
    });
    Some(
        panel(t)
            .key("completions")
            .role("listbox")
            .label("Functions")
            .anchored(anchor, Side::Bottom, Align::Start, 6.0)
            .instant_changes()
            .child(col().w(340.0).padding(5.0).children(rows)),
    )
}

/// The apps that can be given Tables' tools, each with a button to do it.
#[cfg(unix)]
fn agents(app: &App, t: &Theme, hair: f32) -> El {
    let line = |s: String, color: Color| text(s).font(font(12.0, 400.0)).color(color).wrap();
    let mut list = col()
        .w(320.0)
        .padding(14.0)
        .gap(12.0)
        .child(
            col()
                .gap(3.0)
                .child(
                    text("Work on tables with AI")
                        .font(font(13.0, 600.0))
                        .color(t.text),
                )
                .child(line(
                    "Connected apps can create, read, and edit your tables.".into(),
                    t.muted,
                )),
        )
        .child(el().w_full().h(hair).fill(t.edge));
    if app.connect.agents.is_empty() {
        list = list.child(line(
            "Install the Claude or ChatGPT desktop app to connect it here.".into(),
            t.muted,
        ));
    }
    for agent in &app.connect.agents {
        let (kind, name) = (agent.kind, agent.kind.name());
        let on = agent.is_connected();
        let (status, ink) = match &agent.state {
            Err(why) => (why.clone(), t.danger),
            Ok(_) if agent.changed => (format!("Restart {name} to finish"), t.text),
            Ok(true) => ("Connected".into(), t.accent),
            Ok(false) => (kind.about().into(), t.muted),
        };
        let face = el().size(32.0, 32.0);
        let face = match &agent.icon {
            Some(image) => face.pixels(image.pixels()),
            None => face,
        };
        let verb = if on { "Disconnect" } else { "Connect" };
        let act = el()
            .key(format!("connect-{name}"))
            .role("button")
            .label(format!("{verb} {name}"))
            .focusable(true)
            .h(26.0)
            .px(11.0)
            .center()
            .radius(13.0)
            .fill(if on { t.field } else { t.accent })
            .press_scale(0.96)
            .child(
                text(verb)
                    .font(font(12.0, 500.0))
                    .color(if on { t.text } else { t.on_accent }),
            )
            .on_press(move |s: &mut App| s.connect.set(kind, !on));
        list = list.child(
            row()
                .w_full()
                .gap(10.0)
                .items_center()
                .child(face)
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(1.0)
                        .child(text(name).font(font(13.0, 500.0)).color(t.text))
                        .child(line(status, ink)),
                )
                .child(act),
        );
    }
    panel(t)
        .key("agents-panel")
        .role("dialog")
        .label("Connect Claude or ChatGPT")
        .anchored("agents", Side::Top, Align::Start, 6.0)
        .on_escape(|s: &mut App, _| s.popover = None)
        .child(list)
}

/// A −/+ stepper: decrease button, the shown value, increase button.
fn stepper(
    t: &Theme,
    key: &str,
    shown: String,
    dec: impl Fn(&mut App) + 'static,
    inc: impl Fn(&mut App) + 'static,
) -> El {
    row()
        .key(key.to_string())
        .gap(2.0)
        .items_center()
        .child(
            button(t, &format!("{key}-dec"), "Decrease")
                .on_press(move |s: &mut App, _: &mut Tx| dec(s))
                .child(text("−").font(font(14.0, 400.0)).color(t.text)),
        )
        .child(
            text(shown)
                .font(font(12.0, 500.0))
                .color(t.text)
                .w(44.0)
                .align(Align::Center),
        )
        .child(
            button(t, &format!("{key}-inc"), "Increase")
                .on_press(move |s: &mut App, _: &mut Tx| inc(s))
                .child(text("+").font(font(14.0, 400.0)).color(t.text)),
        )
}

/// A segmented row of choice chips; `act` receives the chosen index.
fn seg_row(t: &Theme, key: &str, choices: &[&str], current: usize, act: fn(&mut App, usize)) -> El {
    row()
        .key(key.to_string())
        .gap(4.0)
        .items_center()
        .children(choices.iter().enumerate().map(|(i, label)| {
            let on = i == current;
            let chip = button(t, &format!("{key}-{i}"), label).checked(on);
            let chip = if on { chip.fill(on_fill(t)) } else { chip };
            chip.on_press(move |s: &mut App, _: &mut Tx| act(s, i))
                .child(text(*label).font(font(12.0, 500.0)).color(if on {
                    t.text
                } else {
                    t.muted
                }))
        }))
}

/// The print panel (⌘P): what to print and at what scale, then the native
/// macOS print dialog (or Save PDF…) does the rest.
fn print_panel(app: &App, t: &Theme) -> El {
    use crate::print_sheet::{MarginPreset, Orientation, Paper, PrintArea, ScaleMode};
    let s = &app.print;
    let pages = crate::print_sheet::page_count(app, s);
    let lab = |label: &str| {
        text(label.to_string())
            .font(font(12.5, 400.0))
            .color(t.muted)
            .w(92.0)
    };
    let chip = |key: &'static str, label: &'static str, on: bool, act: fn(&mut App)| {
        let chip = button(t, key, label).checked(on);
        let chip = if on { chip.fill(on_fill(t)) } else { chip };
        chip.on_press(move |s: &mut App, _: &mut Tx| act(s)).child(
            text(label)
                .font(font(12.0, 500.0))
                .color(if on { t.text } else { t.muted }),
        )
    };
    panel(t)
        .key("print-panel")
        .role("dialog")
        .label("Print")
        .anchored("more", Side::Bottom, Align::End, 6.0)
        .on_escape(|s: &mut App, _| s.popover = None)
        .child(
            col()
                .w(500.0)
                .padding(14.0)
                .gap(8.0)
                .child(
                    text(format!(
                        "Print — {}",
                        if app.doc().title.is_empty() {
                            "Untitled"
                        } else {
                            &app.doc().title
                        }
                    ))
                    .font(font(13.0, 600.0))
                    .color(t.text),
                )
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .items_center()
                        .child(lab("Print area"))
                        .child(chip(
                            "print-area-used",
                            "Used range",
                            s.area == PrintArea::Used,
                            |a: &mut App| a.print.area = PrintArea::Used,
                        ))
                        .child(chip(
                            "print-area-selection",
                            "Selection",
                            s.area == PrintArea::Selection,
                            |a: &mut App| a.print.area = PrintArea::Selection,
                        )),
                )
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .items_center()
                        .child(lab("Scale"))
                        .child(chip(
                            "print-scale-actual",
                            "Actual size",
                            s.scale_mode == ScaleMode::Actual,
                            |a: &mut App| a.print.scale_mode = ScaleMode::Actual,
                        ))
                        .child(stepper(
                            t,
                            "print-pct",
                            format!("{}%", s.scale_pct),
                            |a: &mut App| {
                                a.print.scale_pct = (a.print.scale_pct.saturating_sub(10)).max(10)
                            },
                            |a: &mut App| a.print.scale_pct = (a.print.scale_pct + 10).min(400),
                        ))
                        .child(chip(
                            "print-scale-fit",
                            "Fit to",
                            s.scale_mode == ScaleMode::Fit,
                            |a: &mut App| a.print.scale_mode = ScaleMode::Fit,
                        ))
                        .child(stepper(
                            t,
                            "print-fit-w",
                            format!("{} wide", s.fit_w),
                            |a: &mut App| a.print.fit_w = a.print.fit_w.saturating_sub(1).max(1),
                            |a: &mut App| a.print.fit_w = (a.print.fit_w + 1).min(16),
                        ))
                        .child(text("×").color(t.muted))
                        .child(stepper(
                            t,
                            "print-fit-h",
                            format!("{} tall", s.fit_h),
                            |a: &mut App| a.print.fit_h = a.print.fit_h.saturating_sub(1),
                            |a: &mut App| a.print.fit_h = (a.print.fit_h + 1).min(16),
                        )),
                )
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .items_center()
                        .child(lab("Margins"))
                        .child(seg_row(
                            t,
                            "print-margins",
                            &["Normal ½″", "Narrow ¼″", "Custom…"],
                            match s.margins {
                                MarginPreset::Normal => 0,
                                MarginPreset::Narrow => 1,
                                MarginPreset::Custom => 2,
                            },
                            |a: &mut App, i: usize| {
                                a.print.set_preset(match i {
                                    0 => MarginPreset::Normal,
                                    1 => MarginPreset::Narrow,
                                    _ => MarginPreset::Custom,
                                });
                            },
                        )),
                )
                .children(
                    (s.margins == MarginPreset::Custom)
                        .then(|| {
                            row()
                                .w_full()
                                .gap(8.0)
                                .items_center()
                                .child(lab("Top / Right"))
                                .child(stepper(
                                    t,
                                    "print-m-top",
                                    format!("{:.2}″", s.margin_in[0]),
                                    |a: &mut App| {
                                        a.print.margin_in[0] = (a.print.margin_in[0] - 0.1).max(0.0)
                                    },
                                    |a: &mut App| {
                                        a.print.margin_in[0] = (a.print.margin_in[0] + 0.1).min(3.0)
                                    },
                                ))
                                .child(stepper(
                                    t,
                                    "print-m-right",
                                    format!("{:.2}″", s.margin_in[1]),
                                    |a: &mut App| {
                                        a.print.margin_in[1] = (a.print.margin_in[1] - 0.1).max(0.0)
                                    },
                                    |a: &mut App| {
                                        a.print.margin_in[1] = (a.print.margin_in[1] + 0.1).min(3.0)
                                    },
                                ))
                                .child(lab("Bottom / Left"))
                                .child(stepper(
                                    t,
                                    "print-m-bottom",
                                    format!("{:.2}″", s.margin_in[2]),
                                    |a: &mut App| {
                                        a.print.margin_in[2] = (a.print.margin_in[2] - 0.1).max(0.0)
                                    },
                                    |a: &mut App| {
                                        a.print.margin_in[2] = (a.print.margin_in[2] + 0.1).min(3.0)
                                    },
                                ))
                                .child(stepper(
                                    t,
                                    "print-m-left",
                                    format!("{:.2}″", s.margin_in[3]),
                                    |a: &mut App| {
                                        a.print.margin_in[3] = (a.print.margin_in[3] - 0.1).max(0.0)
                                    },
                                    |a: &mut App| {
                                        a.print.margin_in[3] = (a.print.margin_in[3] + 0.1).min(3.0)
                                    },
                                ))
                        })
                        .into_iter()
                        .collect::<Vec<_>>(),
                )
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .items_center()
                        .child(lab("Paper"))
                        .child(seg_row(
                            t,
                            "print-paper",
                            &["Letter", "A4", "Legal"],
                            match s.paper {
                                Paper::Letter => 0,
                                Paper::A4 => 1,
                                Paper::Legal => 2,
                            },
                            |a: &mut App, i: usize| {
                                a.print.paper = match i {
                                    0 => Paper::Letter,
                                    1 => Paper::A4,
                                    _ => Paper::Legal,
                                };
                            },
                        ))
                        .child(text("Orientation").font(font(12.5, 400.0)).color(t.muted))
                        .child(seg_row(
                            t,
                            "print-orientation",
                            &["Auto", "Portrait", "Landscape"],
                            match s.orientation {
                                Orientation::Auto => 0,
                                Orientation::Portrait => 1,
                                Orientation::Landscape => 2,
                            },
                            |a: &mut App, i: usize| {
                                a.print.orientation = match i {
                                    0 => Orientation::Auto,
                                    1 => Orientation::Portrait,
                                    _ => Orientation::Landscape,
                                };
                            },
                        )),
                )
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .items_center()
                        .child(lab("Options"))
                        .child(chip(
                            "print-gridlines",
                            "Gridlines",
                            s.gridlines,
                            |a: &mut App| a.print.gridlines = !a.print.gridlines,
                        ))
                        .child(chip(
                            "print-repeat",
                            "Repeat header row",
                            s.repeat_header,
                            |a: &mut App| a.print.repeat_header = !a.print.repeat_header,
                        ))
                        .child(chip(
                            "print-bw",
                            "Black & white",
                            s.black_white,
                            |a: &mut App| a.print.black_white = !a.print.black_white,
                        )),
                )
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .items_center()
                        .child(lab("Header"))
                        .child(
                            row()
                                .grow(1.0)
                                .min_w(0.0)
                                .h(28.0)
                                .px(8.0)
                                .items_center()
                                .radius(8.0)
                                .fill(t.field)
                                .child(
                                    text_input(&app.print_header, font(13.0, 400.0))
                                        .key("print-header")
                                        .label("Header")
                                        .placeholder("Header text", t.muted)
                                        .single_line()
                                        .color(t.text)
                                        .caret(t.accent, t.accent.alpha(0.25))
                                        .align_y(Align::Center)
                                        .no_focus_ring()
                                        .grow(1.0)
                                        .h_full()
                                        .on_edit(|s: &mut App| &mut s.print_header),
                                ),
                        ),
                )
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .items_center()
                        .child(lab("Footer"))
                        .child(
                            row()
                                .grow(1.0)
                                .min_w(0.0)
                                .h(28.0)
                                .px(8.0)
                                .items_center()
                                .radius(8.0)
                                .fill(t.field)
                                .child(
                                    text_input(&app.print_footer, font(13.0, 400.0))
                                        .key("print-footer")
                                        .label("Footer")
                                        .placeholder("Page &P of &N", t.muted)
                                        .single_line()
                                        .color(t.text)
                                        .caret(t.accent, t.accent.alpha(0.25))
                                        .align_y(Align::Center)
                                        .no_focus_ring()
                                        .grow(1.0)
                                        .h_full()
                                        .on_edit(|s: &mut App| &mut s.print_footer),
                                ),
                        ),
                )
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .items_center()
                        .child(
                            text(if pages == 0 {
                                "Nothing to print".to_string()
                            } else {
                                format!("≈ {pages} pages")
                            })
                            .font(font(12.0, 400.0))
                            .color(t.muted)
                            .grow(1.0),
                        )
                        .child(
                            button(t, "print-save-pdf", "Save PDF…")
                                .fill(t.field)
                                .on_press(|s: &mut App, tx: &mut Tx| save_pdf(s, tx))
                                .child(text("Save PDF…").font(font(12.0, 600.0)).color(t.text)),
                        )
                        .child(
                            button(t, "print-cancel", "Cancel")
                                .fill(t.field)
                                .on_press(|s: &mut App| s.popover = None)
                                .child(text("Cancel").font(font(12.0, 600.0)).color(t.text)),
                        )
                        .child(
                            button(t, "print-go", "Print")
                                .fill(t.accent)
                                .on_press(|s: &mut App, tx: &mut Tx| print_now(s, tx))
                                .child(text("Print").font(font(12.0, 600.0)).color(t.on_accent)),
                        ),
                ),
        )
}

/// Builds the PDF and hands it to the native print dialog. Runs on the main
/// thread, as Rune's macOS printing requires.
fn print_now(app: &mut App, tx: &mut Tx) {
    let settings = app.print.clone();
    match crate::print_sheet::build_pdf(app, &settings) {
        Ok(bytes) => {
            app.popover = None;
            let job = if app.doc().title.is_empty() {
                "Untitled".to_string()
            } else {
                app.doc().title.clone()
            };
            let (cw, ch) = crate::print_sheet::layout(app, &settings).map_or((0.0, 0.0), |l| {
                (
                    (l.area.min.col..=l.area.max.col)
                        .map(|c| app.sheet().width(c))
                        .sum(),
                    l.rows.len() as f32 * crate::grid::ROW_H,
                )
            });
            let opts = settings.rune_options(&job, cw, ch);
            match rune::print::print_pdf(bytes, opts) {
                Ok(rune::print::PrintOutcome::Unsupported) => {
                    tx.announce(
                        "Printing is not available in this environment.",
                        rune::LiveRegion::Assertive,
                    );
                }
                Ok(_) => {}
                Err(e) => tx.announce(format!("Couldn’t print: {e}"), rune::LiveRegion::Assertive),
            }
        }
        Err(e) => tx.announce(e, rune::LiveRegion::Assertive),
    }
}

/// Builds the same PDF and writes it where the person picks.
fn save_pdf(app: &mut App, tx: &mut Tx) {
    let settings = app.print.clone();
    let Ok(bytes) = crate::print_sheet::build_pdf(app, &settings) else {
        tx.announce(
            "There is nothing to print.".to_string(),
            rune::LiveRegion::Assertive,
        );
        return;
    };
    let name = if app.doc().title.is_empty() {
        "Untitled"
    } else {
        &app.doc().title
    };
    let options = rune::FileDialogOptions {
        title: "Save PDF".into(),
        file_name: Some(format!("{}.pdf", name.replace(['/', ':'], "-"))),
        ..Default::default()
    };
    tx.save_file(options, move |_: &mut App, picked, tx| {
        if let Ok(Some(path)) = picked
            && let Err(e) = std::fs::write(&path, &bytes)
        {
            tx.announce(
                format!("Couldn’t save PDF: {e}"),
                rune::LiveRegion::Assertive,
            );
        }
    });
}

/// A column's filter dropdown, anchored to its header funnel: sort rows, a
/// value search, the checklist of distinct values with counts, OK/Cancel.
/// Ticks are pending until OK (`App::filter_pending`).
fn filter_panel(app: &App, t: &Theme, column: u32) -> El {
    use crate::engine::col_name;
    let values = app.filter_values(column);
    let q = app.filter_search.text.to_lowercase();
    let shown: Vec<&(String, usize)> = values
        .iter()
        .filter(|(v, _)| q.is_empty() || v.to_lowercase().contains(&q))
        .collect();
    let all_ticked = values.iter().all(|(v, _)| app.filter_pending.contains(v));
    let check = |key: String, ticked: bool| {
        let box_el = el()
            .key(key)
            .size(15.0, 15.0)
            .radius(4.0)
            .center()
            .border(1.0, t.muted);
        if ticked {
            box_el
                .fill(t.accent)
                .child(icon(&icons::CHECK, 10.0).color(t.on_accent))
        } else {
            box_el
        }
    };
    let sort_row = |key: &'static str, label: &'static str, descending: bool| {
        row()
            .key(key)
            .role("button")
            .label(label.to_string())
            .w_full()
            .h(26.0)
            .px(8.0)
            .items_center()
            .radius(6.0)
            .hover(t.hover)
            .on_press(move |s: &mut App, tx: &mut Tx| {
                s.sort_column(column, descending, tx);
                s.popover = None;
            })
            .child(text(label).font(font(13.0, 400.0)).color(t.text))
    };
    let list_rows: Vec<El> = shown
        .iter()
        .take(500)
        .enumerate()
        .map(|(i, (value, count))| {
            let ticked = app.filter_pending.contains(value);
            let shown_value = if value.is_empty() {
                "(Blanks)".to_string()
            } else {
                (*value).clone()
            };
            let value = (*value).clone();
            row()
                .key(format!("filter-value-{column}-{i}"))
                .role("button")
                .label(shown_value.clone())
                .checked(ticked)
                .focusable(true)
                .w_full()
                .h(26.0)
                .px(8.0)
                .gap(8.0)
                .items_center()
                .radius(6.0)
                .hover(t.hover)
                .on_press(move |s: &mut App| {
                    if let Some(at) = s.filter_pending.iter().position(|v| *v == value) {
                        s.filter_pending.remove(at);
                    } else {
                        s.filter_pending.push(value.clone());
                    }
                })
                .child(check(format!("filter-check-{column}-{i}"), ticked))
                .child(
                    text(shown_value)
                        .font(font(13.0, 400.0))
                        .color(t.text)
                        .truncate()
                        .grow(1.0)
                        .min_w(0.0),
                )
                .child(
                    text(count.to_string())
                        .font(font(11.0, 400.0))
                        .color(t.muted),
                )
        })
        .collect();
    panel(t)
        .key("filter-dropdown")
        .role("dialog")
        .label(format!("Filter Column {}", col_name(column)))
        .anchored(format!("col-{column}"), Side::Bottom, Align::Start, 4.0)
        .on_escape(|s: &mut App, _| s.popover = None)
        .child(
            col()
                .w(250.0)
                .padding(8.0)
                .child(sort_row("filter-sort-asc", "Sort Ascending", false))
                .child(sort_row("filter-sort-desc", "Sort Descending", true))
                .child(el().w_full().h(1.0).fill(t.edge).my(6.0))
                .child(
                    row()
                        .w_full()
                        .h(28.0)
                        .px(8.0)
                        .gap(6.0)
                        .items_center()
                        .radius(8.0)
                        .fill(t.field)
                        .child(icon(&icons::SEARCH, 13.0).color(t.muted))
                        .child(
                            text_input(&app.filter_search, font(13.0, 400.0))
                                .key("filter-search")
                                .label("Search values")
                                .placeholder("Search values", t.muted)
                                .single_line()
                                .color(t.text)
                                .caret(t.accent, t.accent.alpha(0.25))
                                .align_y(Align::Center)
                                .no_focus_ring()
                                .grow(1.0)
                                .h_full()
                                .on_edit(|s: &mut App| &mut s.filter_search),
                        ),
                )
                .child(
                    row()
                        .key("filter-select-all")
                        .role("button")
                        .label("Select All")
                        .checked(all_ticked)
                        .focusable(true)
                        .w_full()
                        .h(26.0)
                        .px(8.0)
                        .gap(8.0)
                        .items_center()
                        .radius(6.0)
                        .hover(t.hover)
                        .on_press(move |s: &mut App| {
                            if all_ticked {
                                s.filter_pending.clear();
                            } else {
                                s.filter_pending = s
                                    .filter_values(column)
                                    .into_iter()
                                    .map(|(v, _)| v)
                                    .collect();
                            }
                        })
                        .child(check("filter-check-all".to_string(), all_ticked))
                        .child(text("(Select All)").font(font(13.0, 600.0)).color(t.text)),
                )
                .child(
                    col()
                        .key("filter-values")
                        .w_full()
                        .h(190.0)
                        .scroll(ScrollSpec {
                            stick_bottom: false,
                        })
                        .children(list_rows),
                )
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .items_center()
                        .justify_end()
                        .child(
                            button(t, "filter-cancel", "Cancel")
                                .fill(t.field)
                                .on_press(|s: &mut App| s.popover = None)
                                .child(text("Cancel").font(font(12.0, 600.0)).color(t.text)),
                        )
                        .child(
                            button(t, "filter-ok", "OK")
                                .fill(t.accent)
                                .on_press(|s: &mut App, tx: &mut Tx| s.apply_filter_dropdown(tx))
                                .child(text("OK").font(font(12.0, 600.0)).color(t.on_accent)),
                        ),
                ),
        )
}

/// The shift-cells picker for a partial ⌃−/⌃+ selection.
fn shift_panel(app: &App, t: &Theme, delete: bool) -> El {
    use crate::engine::Shift;
    let choices: [(Shift, &str); 2] = if delete {
        [
            (Shift::Up, "Shift cells up"),
            (Shift::Left, "Shift cells left"),
        ]
    } else {
        [
            (Shift::Down, "Shift cells down"),
            (Shift::Right, "Shift cells right"),
        ]
    };
    let radios: Vec<El> = choices
        .iter()
        .map(|&(dir, label)| {
            let on = app.shift_dir == dir;
            let dot = el()
                .size(14.0, 14.0)
                .radius(7.0)
                .center()
                .border(1.5, if on { t.accent } else { t.muted })
                .child(if on {
                    el().size(7.0, 7.0).radius(3.5).fill(t.accent)
                } else {
                    el()
                });
            row()
                .key(format!("shift-{dir:?}"))
                .role("button")
                .label(label.to_string())
                .checked(on)
                .focusable(true)
                .w_full()
                .h(28.0)
                .px(8.0)
                .gap(8.0)
                .items_center()
                .radius(6.0)
                .hover(t.hover)
                .on_press(move |s: &mut App| s.shift_dir = dir)
                .child(dot)
                .child(text(label).font(font(13.0, 400.0)).color(t.text))
        })
        .collect();
    panel(t)
        .key("shift-panel")
        .role("dialog")
        .label(if delete {
            "Delete Cells"
        } else {
            "Insert Cells"
        })
        .anchored(grid::SCROLLER, Side::Top, Align::Center, 8.0)
        .on_escape(|s: &mut App, _| s.popover = None)
        .child(
            col()
                .w(230.0)
                .padding(10.0)
                .gap(4.0)
                .child(
                    text(if delete {
                        "Delete Cells"
                    } else {
                        "Insert Cells"
                    })
                    .font(font(13.0, 600.0))
                    .color(t.text)
                    .pb(2.0),
                )
                .children(radios)
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .items_center()
                        .justify_end()
                        .pt(6.0)
                        .child(
                            button(t, "shift-cancel", "Cancel")
                                .fill(t.field)
                                .on_press(|s: &mut App| s.popover = None)
                                .child(text("Cancel").font(font(12.0, 600.0)).color(t.text)),
                        )
                        .child(
                            button(t, "shift-ok", "OK")
                                .fill(t.accent)
                                .on_press(|s: &mut App, tx: &mut Tx| s.apply_shift(tx))
                                .child(text("OK").font(font(12.0, 600.0)).color(t.on_accent)),
                        ),
                ),
        )
}

/// The find bar (⌘F): a query field with the match count, steppers, and the
/// match options. Matches themselves are highlighted in the grid (see
/// `grid::marks`) and recomputed by `App::refind` as the query changes.
fn find_panel(app: &App, t: &Theme) -> El {
    let matches = &app.find_matches;
    let count = if app.find.text.is_empty() {
        String::new()
    } else if matches.is_empty() {
        "No matches".to_string()
    } else {
        match matches.iter().position(|p| *p == app.sel().active) {
            Some(i) => format!("{} of {}", i + 1, matches.len()),
            None => format!("{} matches", matches.len()),
        }
    };
    let step = |key: &'static str, label: &'static str, glyph: &'static str, forward: bool| {
        button(t, key, label)
            .on_press(move |s: &mut App, tx: &mut Tx| s.find_step(forward, tx))
            .child(text(glyph).font(font(16.0, 400.0)).color(t.text))
    };
    let chip = |key: &'static str, label: &'static str, on: bool, act: fn(&mut App)| {
        let chip = button(t, key, label).checked(on);
        let chip = if on { chip.fill(on_fill(t)) } else { chip };
        chip.on_press(move |s: &mut App, _: &mut Tx| {
            act(s);
            s.refind();
        })
        .child(
            text(label)
                .font(font(12.0, 500.0))
                .color(if on { t.text } else { t.muted }),
        )
    };
    panel(t)
        .key("find-panel")
        .role("dialog")
        .label("Find")
        .anchored("find", Side::Bottom, Align::End, 6.0)
        .on_escape(|s: &mut App, _| s.popover = None)
        .child(
            col()
                .w(340.0)
                .padding(12.0)
                .gap(10.0)
                .child(
                    row()
                        .w_full()
                        .gap(6.0)
                        .items_center()
                        .child(
                            row()
                                .grow(1.0)
                                .min_w(0.0)
                                .h(30.0)
                                .px(8.0)
                                .gap(6.0)
                                .items_center()
                                .radius(8.0)
                                .fill(t.field)
                                .child(icon(&icons::SEARCH, 14.0).color(t.muted))
                                .child(
                                    text_input(&app.find, font(13.0, 400.0))
                                        .key("find-field")
                                        .label("Find")
                                        .placeholder("Find in sheet", t.muted)
                                        .single_line()
                                        .color(t.text)
                                        .caret(t.accent, t.accent.alpha(0.25))
                                        .align_y(Align::Center)
                                        .no_focus_ring()
                                        .select_all_on_focus(true)
                                        .grow(1.0)
                                        .h_full()
                                        .on_edit(|s: &mut App| &mut s.find)
                                        .on_submit(|s: &mut App, tx: &mut Tx| {
                                            s.find_step(true, tx);
                                        }),
                                ),
                        )
                        .child(
                            text(count.clone())
                                .font(font(12.0, 400.0))
                                .color(if count == "No matches" {
                                    t.danger
                                } else {
                                    t.muted
                                })
                                .pr(2.0),
                        )
                        .child(step("find-prev", "Previous Match", "‹", false))
                        .child(step("find-next", "Next Match", "›", true))
                        .child(
                            icon_button(t, "find-close", "Close Find", &icons::CLOSE, false)
                                .on_press(|s: &mut App| s.popover = None),
                        ),
                )
                .child(
                    row()
                        .w_full()
                        .gap(6.0)
                        .items_center()
                        .child(chip(
                            "find-case",
                            "Match case",
                            app.find_case,
                            |s: &mut App| s.find_case = !s.find_case,
                        ))
                        .child(chip(
                            "find-whole",
                            "Whole cell",
                            app.find_whole,
                            |s: &mut App| s.find_whole = !s.find_whole,
                        ))
                        .child(chip(
                            "find-values",
                            "Values",
                            !app.find_formulas,
                            |s: &mut App| s.find_formulas = false,
                        ))
                        .child(chip(
                            "find-formulas",
                            "Formulas",
                            app.find_formulas,
                            |s: &mut App| s.find_formulas = true,
                        )),
                ),
        )
}

/// The active cell's colour of the kind a popover changes.
fn chosen(app: &App, p: Popover) -> Option<Tint> {
    let style = app.style();
    if p == Popover::Fill {
        style.fill
    } else {
        style.color
    }
}

fn palette(app: &App, t: &Theme, p: Popover) -> El {
    let panel = panel(t)
        .key("palette")
        .on_escape(|s: &mut App, _| s.popover = None);
    if p == Popover::Fill {
        return panel
            .label("Fill Color")
            .anchored("fill-color", Side::Bottom, Align::Center, 8.0)
            .instant_changes()
            .child(fills(app, t));
    }
    // One row: the default text colour first, then each colour, all as solid dots.
    let now = chosen(app, p);
    let dot = |tint: Option<Tint>| {
        let (name, ink) = tint.map_or(("Default".into(), t.text), |c| (c.name(), t.ink(c)));
        let e = el()
            .key(format!("tint-{name}"))
            .role("button")
            .label(name)
            .checked(now == tint)
            .focusable(true)
            .size(SWATCH, SWATCH)
            .center()
            .radius(SWATCH / 2.0)
            .fill(ink)
            .press_scale(0.92)
            .on_press(move |s: &mut App, tx: &mut Tx| s.tint(false, tint, tx));
        // Text colours are dark in light mode and light in dark, so the background stands out.
        if now == tint {
            chosen_ring(e, t, t.bg)
        } else {
            e.child(el())
        }
    };
    let all: Vec<Option<Tint>> = std::iter::once(None).chain(Tint::ALL.map(Some)).collect();
    panel
        .label("Text Color")
        .anchored("text-color", Side::Bottom, Align::Center, 8.0)
        .child(
            row()
                .padding(12.0)
                .gap(6.0)
                .children(all.into_iter().map(dot)),
        )
}

const SWATCH: f32 = 22.0;

/// Marks the chosen swatch with a ring that stands off it on the panel, so it shows on any colour.
fn chosen_ring(e: El, t: &Theme, check: Color) -> El {
    e.box_shadow(Shadow {
        spread: 4.0,
        color: t.accent,
        ..Shadow::default()
    })
    .box_shadow(Shadow {
        spread: 2.0,
        color: t.panel,
        ..Shadow::default()
    })
    .child(icon(&icons::CHECK, 12.0).color(check))
}

/// Every fill: a column for each colour, pale to deep.
fn fills(app: &App, t: &Theme) -> El {
    let now = app.style().fill;
    let dot = |tint: Option<Tint>| {
        let on = now == tint;
        let (name, face, edge) = match tint {
            // An empty cell, drawn as one.
            None => ("No Fill".to_string(), t.bg, t.text.alpha(0.18)),
            Some(c) => (c.fill_name(), t.fill(c), t.ink(c).alpha(0.18)),
        };
        let e = el()
            .key(format!(
                "tint-{}",
                tint.map_or("No Fill".into(), Tint::name)
            ))
            .role("button")
            .label(name)
            .checked(on)
            .focusable(true)
            .size(SWATCH, SWATCH)
            .center()
            .radius(SWATCH / 2.0)
            .fill(face)
            .border(1.0, edge)
            .press_scale(0.92)
            .on_press(move |s: &mut App, tx: &mut Tx| s.tint(true, tint, tx));
        if on {
            chosen_ring(e, t, t.text)
        } else {
            e.child(el())
        }
    };
    let all: Vec<Option<Tint>> = Tint::fills().collect();
    let rows = all
        .chunks(Tint::ALL.len())
        .map(|r| row().gap(6.0).children(r.iter().map(|c| dot(*c))));
    col().padding(12.0).gap(6.0).children(rows)
}
