//! The app as a person uses it: real keys and pointer events against a window with no screen.

use rune::prefs::Prefs;
use rune::{Env, GesturePhase, Key, KeyEvent, Mods, Runtime, WheelEvent};

use crate::app::App;
use crate::engine::Pos;
use crate::store::{self, Doc};

struct Window {
    rt: Runtime<App>,
}

fn pos(name: &str) -> Pos {
    let split = name.find(|c: char| c.is_ascii_digit()).unwrap();
    let col = name[..split]
        .bytes()
        .fold(0, |n, b| n * 26 + u32::from(b - b'A') + 1)
        - 1;
    Pos::new(col, name[split..].parse::<u32>().unwrap() - 1)
}

impl Window {
    fn open() -> Self {
        let app = crate::build(|| App::with(Prefs::memory()));
        let mut rt = app.headless_runtime((1180.0, 760.0), Env::new(false, 2.0));
        rt.use_clipboard(&rune::clipboard::memory());
        let mut w = Self { rt };
        w.frames(3);
        w
    }

    /// A window on a new, empty table.
    fn blank() -> Self {
        let mut w = Self::open();
        w.click("new");
        w
    }

    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.rt.frame(1.0 / 60.0);
        }
    }

    fn click(&mut self, key: &str) {
        self.rt.click(key);
        self.frames(2);
    }

    /// The middle of a cell in the window, whether or not it holds anything.
    fn at(&self, name: &str) -> (f32, f32) {
        let p = pos(name);
        let app = &self.rt.state;
        let [vx, vy, ..] = app.viewport;
        let [sx, sy] = app.scroll.get();
        let left: f32 = (0..p.col).map(|c| app.sheet().width(c)).sum();
        let x = vx + crate::grid::GUTTER + left + app.sheet().width(p.col) / 2.0 - sx;
        (
            x,
            vy + crate::grid::HEAD_H + (p.row as f32 + 0.5) * crate::grid::ROW_H - sy,
        )
    }

    fn click_cell(&mut self, name: &str) {
        self.drag(self.at(name), self.at(name));
    }

    fn drag(&mut self, from: (f32, f32), to: (f32, f32)) {
        self.rt.pointer_move(from.0, from.1);
        self.rt.pointer_down(from.0, from.1);
        self.frames(1);
        if from != to {
            for i in 1..=4 {
                let t = i as f32 / 4.0;
                self.rt
                    .pointer_move(from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
                self.frames(1);
            }
        }
        self.rt.pointer_up(to.0, to.1);
        // Long enough that the next press isn't a double click.
        self.frames(40);
    }

    /// A trackpad scroll over an element: fingers land, move by each step, and lift, then the
    /// system coasts. Browsers send only the movement.
    fn trackpad(&mut self, key: &str, steps: &[(f32, f32)], phases: bool) {
        let (x, y) = self.rt.find(key).unwrap();
        self.rt.pointer_move(x, y);
        let send = |w: &mut Self, dx, dy, phase, momentum| {
            let mut ev = WheelEvent::new(dx, dy);
            ev = ev.phase(phase).momentum(momentum).precise(true);
            (ev.x, ev.y) = (x, y);
            w.rt.wheel_event(ev);
            w.frames(1);
        };
        if phases {
            send(self, 0.0, 0.0, GesturePhase::Began, false);
        }
        for (dx, dy) in steps {
            send(self, *dx, *dy, GesturePhase::Moved, false);
        }
        if phases {
            send(self, 0.0, 0.0, GesturePhase::Ended, false);
            let (dx, dy) = *steps.last().unwrap();
            send(self, 0.0, 0.0, GesturePhase::Began, true);
            send(self, dx, dy, GesturePhase::Moved, true);
            send(self, 0.0, 0.0, GesturePhase::Ended, true);
        }
        self.frames(40);
    }

    fn press(&mut self, key: Key, mods: Mods) {
        let mut event = KeyEvent::from(key);
        event.mods = mods;
        self.rt.key(event);
        self.frames(1);
    }

    fn cmd(&mut self, c: char) {
        self.press(Key::Command(c), Mods::CMD);
    }

    /// Types text a character at a time; `\n` is Return and `\t` is Tab.
    fn keys(&mut self, text: &str) {
        for c in text.chars() {
            match c {
                '\n' => self.press(Key::Enter, Mods::NONE),
                '\t' => self.press(Key::Tab, Mods::NONE),
                _ => self.press(Key::Text(c.to_string()), Mods::NONE),
            }
        }
    }

    /// A call from a local agent.
    #[cfg(unix)]
    fn agent(&mut self, tool: &str, args: serde_json::Value) -> Result<serde_json::Value, String> {
        let mut reply = Err("not run".into());
        self.rt
            .update(|app, tx| reply = crate::agent::call(app, tool, args, tx));
        self.frames(1);
        reply
    }

    fn input(&self, name: &str) -> &str {
        self.rt.state.sheet().input(pos(name))
    }

    fn shown(&self, name: &str) -> String {
        self.rt.state.calc.display(self.rt.state.sheet(), pos(name))
    }

    fn selected(&self) -> String {
        self.rt.state.sel().rect().to_string()
    }
}

#[test]
fn a_table_fills_in_from_the_keyboard_alone() {
    let mut w = Window::blank();
    w.keys("Item\tCost\nTea\t$4.50\nCake\t$6\nTotal\t=sum(b2:b3\n");
    assert_eq!(w.input("B4"), "=SUM(B2:B3)");
    assert_eq!(w.shown("B4"), "$10.50");
    // Return went back to the column the row began in.
    assert_eq!(w.selected(), "A5");
}

#[test]
fn return_completes_the_usual_function_first() {
    for (typed, name) in [("=su", "SUM"), ("=co", "COUNT"), ("=sub", "SUBSTITUTE")] {
        let mut w = Window::blank();
        w.keys(typed);
        w.keys("\n");
        assert_eq!(w.rt.state.input.text, format!("={name}("));
    }
}

#[test]
fn pressing_cells_while_writing_a_formula_names_them() {
    let mut w = Window::blank();
    w.keys("2\n3\n4\n=sum(");
    w.drag(w.at("A1"), w.at("A3"));
    w.keys(")*");
    w.click_cell("A2");
    // Another press replaces the reference just written.
    w.click_cell("A3");
    w.keys("\n");
    assert_eq!(
        (w.input("A4"), w.shown("A4").as_str()),
        ("=SUM(A1:A3)*A3", "36")
    );
    // With no formula waiting for a cell, a press finishes the entry and selects.
    w.keys("5");
    w.click_cell("C2");
    assert_eq!((w.input("A5"), w.selected().as_str()), ("5", "C2"));
}

#[test]
fn escape_and_undo_give_back_what_was_there() {
    let mut w = Window::blank();
    w.keys("one\n");
    w.click_cell("A1");
    w.keys("two");
    w.press(Key::Escape, Mods::NONE);
    assert!(w.rt.find("table-budget").is_some());
    assert_eq!(w.input("A1"), "one");
    w.keys("two\n");
    w.cmd('z');
    assert_eq!(w.input("A1"), "one");
    w.press(
        Key::Command('z'),
        Mods {
            shift: true,
            ..Mods::CMD
        },
    );
    assert_eq!(w.input("A1"), "two");
}

#[test]
fn a_copied_formula_follows_its_new_place_and_a_cut_one_does_not() {
    let mut w = Window::blank();
    w.keys("1\t10\t=A1+$B$1\n2\n");
    w.click_cell("C1");
    w.cmd('c');
    w.click_cell("C2");
    w.cmd('v');
    w.frames(2);
    assert_eq!((w.input("C2"), w.shown("C2").as_str()), ("=A2+$B$1", "12"));
    w.cmd('x');
    w.click_cell("E5");
    w.cmd('v');
    w.frames(2);
    assert_eq!((w.input("C2"), w.input("E5")), ("", "=A2+$B$1"));
}

#[test]
fn rows_from_another_app_paste_as_cells() {
    let mut w = Window::blank();
    w.click_cell("B2");
    w.rt.paste("Name\tPaid\r\nSam\t$12\r\n");
    w.frames(2);
    assert_eq!(
        (
            w.input("B2"),
            w.input("C2"),
            w.input("B3"),
            w.shown("C3").as_str()
        ),
        ("Name", "Paid", "Sam", "$12.00")
    );
    assert_eq!(w.selected(), "B2:C3");
}

#[test]
fn dragging_the_fill_handle_continues_a_series() {
    let mut w = Window::blank();
    w.keys("10\n20\n");
    w.drag(w.at("A1"), w.at("A2"));
    let handle = w.rt.find("fill-handle").unwrap();
    w.drag(handle, w.at("A5"));
    assert_eq!(
        (w.shown("A3"), w.shown("A5"), w.shown("A6")),
        ("30".into(), "50".into(), String::new())
    );
    assert_eq!(w.selected(), "A1:A5");
    w.cmd('z');
    assert_eq!((w.input("A2"), w.input("A3")), ("20", ""));
}

#[test]
fn the_fill_handle_on_a_kept_header_row_drags_from_below_the_header() {
    let mut w = Window::blank();
    w.keys("Monday\n");
    w.rt.update(|app, tx| {
        app.command("header", tx);
    });
    w.frames(2);
    w.click_cell("A1");
    // The lower part of the dot, which hangs below the header over row 2.
    let (x, y) = w.rt.find("fill-handle").unwrap();
    w.drag((x, y + 4.0), w.at("A3"));
    assert_eq!(
        (w.shown("A2"), w.shown("A3")),
        ("Tuesday".into(), "Wednesday".into())
    );
}

#[test]
fn a_column_drags_wider_and_undoes_in_one_step() {
    let mut w = Window::blank();
    let before = w.rt.state.sheet().width(0);
    let (x, y) = w.rt.find("resize-0").unwrap();
    w.drag((x, y), (x + 60.0, y));
    assert_eq!(w.rt.state.sheet().width(0), before + 60.0);
    w.cmd('z');
    assert_eq!(w.rt.state.sheet().width(0), before);
}

#[test]
fn a_menu_command_and_a_colour_apply_to_the_whole_selection() {
    let mut w = Window::blank();
    w.keys("0.5\n0.25\n");
    w.drag(w.at("A1"), w.at("A2"));
    w.click("format");
    if rune::popup_menu_supported() {
        w.rt.resolve_popup(Some("percent")).unwrap();
    } else {
        w.click("menu-item-percent");
    }
    w.frames(2);
    assert_eq!((w.shown("A1"), w.shown("A2")), ("50%".into(), "25%".into()));
    w.click("fill-color");
    w.click("tint-Green");
    let fill = |n| w.rt.state.sheet().style(pos(n)).fill;
    assert_eq!(
        (fill("A1"), fill("A2"), fill("A3")),
        (
            Some(crate::engine::Tint::Green),
            Some(crate::engine::Tint::Green),
            None
        )
    );
}

#[test]
fn fills_come_in_shades_and_older_tailwind_fills_still_draw() {
    let mut w = Window::blank();
    w.keys("Sky\nSea\n");
    w.click_cell("A1");
    w.click("fill-color");
    assert!(w.rt.find("tint-Sky 400").is_none());
    w.click("tint-Deep Blue");
    assert_eq!(w.rt.state.popover, None);
    // The Light shade keeps the name tables saved before shades, so older versions still read it.
    w.click_cell("A2");
    w.click("fill-color");
    // No fill heads the gray column, which gives up its deepest gray for it.
    assert!(w.rt.find("tint-Deep Gray").is_none());
    w.click("tint-Pale Gray");
    assert_eq!(
        w.rt.state.sheet().style(pos("A2")).fill.unwrap().name(),
        "Pale Gray"
    );
    w.click("fill-color");
    w.click("tint-No Fill");
    assert_eq!(w.rt.state.sheet().style(pos("A2")).fill, None);
    w.click("fill-color");
    w.click("tint-Blue");

    let saved = store::Saved::of(w.rt.state.doc()).json();
    assert!(saved.contains(r#""fill":"Deep Blue""#), "{saved}");
    assert!(saved.contains(r#""fill":"Blue""#), "{saved}");
    let older = saved.replace(r#""fill":"Deep Blue""#, r#""fill":"Sky 400""#);
    let back = store::Saved::parse(&older).unwrap().sheet();
    let fill = back.style(pos("A1")).fill.unwrap();
    assert_eq!(fill.fixed(), Some(0x00BCFF));
    assert_eq!(String::from(fill), "Sky 400");
}

#[test]
fn selected_columns_sort_by_any_one_of_them() {
    let mut w = Window::blank();
    let rows = "Item\tCost\tTwice\tNote\n\
                Tent\t45\t=B2*2\tn1\n\
                Stove\t300\t=B3*2\tn2\n\
                Lamp\t120\t=B4*2\tn3\n\
                Total\t=SUM(B2:B4)\t\t";
    w.rt.update(|app, tx| {
        app.paste(rows, tx);
        app.command("header", tx);
    });
    let column = |w: &Window, c: &str| {
        (1..=5)
            .map(|r| w.shown(&format!("{c}{r}")))
            .collect::<Vec<_>>()
    };
    let sort = |w: &mut Window, id: &str| {
        w.click("more");
        w.rt.resolve_popup(Some(id)).unwrap();
        w.frames(2);
    };
    // Whole columns, starting the drag in A.
    let (a, c) = (w.rt.find("col-0").unwrap(), w.rt.find("col-2").unwrap());
    w.drag(a, c);
    sort(&mut w, "sort-down:1");
    assert_eq!(column(&w, "A"), ["Item", "Stove", "Lamp", "Tent", "Total"]);
    assert_eq!(column(&w, "B"), ["Cost", "300", "120", "45", "465"]);
    assert_eq!(column(&w, "C")[1..4], ["600", "240", "90"]);
    // What isn't selected stays.
    assert_eq!(column(&w, "D")[1..4], ["n1", "n2", "n3"]);

    w.drag(w.at("A2"), w.at("C4"));
    sort(&mut w, "sort-up:1");
    assert_eq!(column(&w, "A")[1..4], ["Tent", "Lamp", "Stove"]);
    w.cmd('z');
    assert_eq!(column(&w, "A")[1..4], ["Stove", "Lamp", "Tent"]);
}

#[test]
fn a_far_cell_is_scrolled_to_and_drawn() {
    let mut w = Window::blank();
    for _ in 0..3 {
        w.press(Key::Down, Mods::CMD);
    }
    w.keys("end");
    w.press(Key::Tab, Mods::NONE);
    w.frames(3);
    let name = Pos::new(0, w.rt.state.sel().active.row).to_string();
    assert_eq!(w.input(&name), "end");
    let (_, y) = w.rt.find(&name).expect("the cell is on screen");
    assert!((100.0..760.0).contains(&y), "drawn at {y}");
    // The wheel brings the top back.
    let (x, y) = (700.0, 400.0);
    w.rt.pointer_move(x, y);
    for _ in 0..40 {
        w.rt.wheel(x, y, 2000.0);
        w.frames(1);
    }
    w.frames(60);
    w.click_cell("B2");
    assert_eq!(w.selected(), "B2");
}

#[test]
fn switching_tables_keeps_an_unfinished_entry_and_its_undo() {
    let mut w = Window::blank();
    w.keys("draft");
    w.click("table-budget");
    assert_eq!(w.rt.state.doc().title, "Monthly Budget");
    let id = w.rt.state.docs[0].id.clone();
    w.click(&format!("table-{id}"));
    assert_eq!(w.input("A1"), "draft");
    w.cmd('z');
    assert_eq!(w.input("A1"), "");
}

#[test]
fn renaming_updates_the_list_and_search_finds_it_by_its_cells() {
    let mut w = Window::blank();
    w.keys("quokka\n");
    w.click("title");
    w.keys("Zoo\n");
    assert_eq!(w.rt.state.docs[0].title, "Zoo");
    w.click("search");
    w.keys("quok");
    let found: Vec<&str> = w.rt.state.listed().map(|d| d.title.as_str()).collect();
    assert_eq!(found, ["Zoo"]);
}

#[test]
fn clicking_the_name_selects_it_and_a_second_click_places_the_caret() {
    let mut w = Window::open();
    assert_eq!(w.rt.state.doc().title, "Monthly Budget");
    w.click("title");
    w.keys("Trip");
    assert_eq!(w.rt.state.title.text, "Trip");
    // Inside the name already being edited, a click puts the caret among its letters.
    w.click("title");
    w.keys("s\n");
    let title = &w.rt.state.doc().title;
    assert_eq!(
        (title.len(), title.replacen('s', "", 1).as_str()),
        (5, "Trip")
    );
}

#[test]
fn a_long_name_gives_way_to_the_tools_in_the_narrowest_window() {
    let mut w = Window::open();
    w.click("title");
    w.keys("Kryptea Program and the Twelve Week Strength Plan\n");
    w.rt.set_viewport((720.0, 760.0), 2.0);
    w.frames(3);
    let rect = |key: &str| {
        let els = w.rt.elements();
        els.into_iter()
            .find(|e| e.key.as_deref() == Some(key))
            .unwrap()
            .rect
    };
    let (name, format) = (rect("title"), rect("format"));
    assert!(
        name[0] + name[2] < format[0],
        "{name:?} runs under {format:?}"
    );
}

#[test]
fn the_list_previews_what_formulas_in_the_first_column_show() {
    let mut w = Window::blank();
    w.keys("=C1\t\tBench press\n");
    let id = w.rt.state.docs[0].id.clone();
    let label = |w: &Window| {
        w.rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(&format!("table-{id}")))
            .and_then(|e| e.label)
            .unwrap()
    };
    assert_eq!(label(&w), "Untitled, Bench press");
    // Off screen, the table has no results of its own until it's opened.
    w.click("table-budget");
    assert_eq!(label(&w), "Untitled, Bench press");
}

#[test]
fn a_saved_table_opens_as_it_was() {
    let mut prefs = Prefs::memory();
    let mut w = Window::open();
    w.click_cell("C3");
    w.keys("$500\n");
    let doc = w.rt.state.doc();
    store::save(&mut prefs, doc);
    store::save_ids(&mut prefs, std::slice::from_ref(doc));
    let back: Vec<Doc> = store::load(&prefs).unwrap();
    assert_eq!((back.len(), back[0].title.as_str()), (1, "Monthly Budget"));
    assert!(back[0].sheet == doc.sheet);
}

#[test]
fn a_long_swipe_deletes_and_undo_puts_the_table_back() {
    for phases in [true, false] {
        let mut w = Window::open();
        let ids =
            |w: &Window| -> Vec<String> { w.rt.state.docs.iter().map(|d| d.id.clone()).collect() };
        let before = ids(&w);
        // Past the buttons, but not far enough to delete, which Notes takes about 3/4 of the row.
        w.trackpad("row-of-trip", &[(-40.0, 2.0); 4], phases);
        assert!(w.rt.state.swipe.is_open("trip") && ids(&w) == before);
        assert!(w.rt.take_haptics().is_empty());
        // Further, and the open table goes, with the next one opening in its place. A trackpad
        // taps once as the swipe gets far enough.
        w.trackpad("row-of-budget", &[(-60.0, 0.0); 4], phases);
        assert_eq!(w.rt.take_haptics().len(), 1);
        assert_eq!(ids(&w), ["trip", "mortgage", "books"]);
        assert_eq!(w.rt.state.doc().id, "trip");
        assert!(!w.rt.state.swipe.is_open("trip"));
        w.cmd('z');
        assert_eq!(ids(&w), before);
        assert_eq!(w.rt.state.doc().title, "Monthly Budget");
        // A press on an uncovered Delete still deletes too.
        w.trackpad("row-of-books", &[(-30.0, 0.0); 4], phases);
        w.click("Delete-books");
        assert_eq!(ids(&w), ["budget", "trip", "mortgage"]);
    }
}

#[test]
fn recently_deleted_keeps_tables_to_recover_or_delete_for_good() {
    let mut w = Window::open();
    for id in ["trip", "books"] {
        w.trackpad(&format!("row-of-{id}"), &[(-30.0, 0.0); 4], true);
        w.click(&format!("Delete-{id}"));
    }
    // An edit after deleting is what Undo takes back first.
    w.click_cell("A1");
    w.keys("x\n");
    w.cmd('z');
    assert!(w.rt.state.docs.iter().all(|d| d.id != "trip"));

    w.click("recently-deleted");
    let listed =
        |w: &Window| -> Vec<String> { w.rt.state.listed().map(|d| d.id.clone()).collect() };
    assert_eq!(listed(&w), ["books", "trip"]);
    assert!(w.rt.find("table-budget").is_none());
    // Here a long swipe only uncovers, since deleting is for good.
    w.trackpad("row-of-trip", &[(-60.0, 0.0); 4], true);
    assert!(w.rt.state.swipe.is_open("trip") && listed(&w).len() == 2);
    w.click("Recover-trip");
    assert_eq!(listed(&w), ["books"]);
    w.press(Key::Escape, Mods::NONE);
    assert!(w.rt.find("table-budget").is_some());
    let ids: Vec<&str> = w.rt.state.docs.iter().map(|d| d.id.as_str()).collect();
    assert_eq!(ids, ["budget", "trip", "mortgage"]);

    w.click("recently-deleted");
    w.trackpad("row-of-books", &[(-30.0, 0.0); 4], true);
    w.click("Delete-books");
    assert!(w.rt.state.deleted.is_empty() && !w.rt.state.showing_deleted);
    assert!(w.rt.find("recently-deleted").is_none());
    assert!(w.rt.state.prefs.get::<String>("table.books").is_none());
}

#[test]
fn a_deleted_table_is_kept_for_thirty_days() {
    let mut prefs = Prefs::memory();
    let now = 100 * store::KEEP_MS;
    let day = 86_400_000;
    let mut deleted = Vec::new();
    for (id, days) in [("old", 30), ("recent", 29)] {
        let doc = Doc::new(id.into(), id.into(), 0, Default::default());
        store::save(&mut prefs, &doc);
        deleted.push(store::Deleted {
            doc,
            at: now - days * day,
        });
    }
    store::save_deleted(&mut prefs, &deleted);
    let kept = store::load_deleted(&mut prefs, now);
    let kept: Vec<&str> = kept.iter().map(|d| d.doc.id.as_str()).collect();
    assert_eq!(kept, ["recent"]);
    assert!(prefs.get::<String>("table.old").is_none());
    assert_eq!(store::load_deleted(&mut prefs, now).len(), 1);
}

#[test]
fn a_small_swipe_a_scroll_or_a_press_leaves_the_list_closed() {
    let mut w = Window::open();
    w.trackpad("row-of-trip", &[(-3.0, 0.0); 5], true);
    assert!(!w.rt.state.swipe.is_open("trip"));
    w.trackpad("row-of-trip", &[(-20.0, -40.0); 5], true);
    assert!(!w.rt.state.swipe.is_open("trip"));
    w.trackpad("row-of-trip", &[(-30.0, 0.0); 4], true);
    // Pressing the uncovered row covers it again without opening the table.
    w.click("table-trip");
    assert!(!w.rt.state.swipe.is_open("trip"));
    assert_eq!(w.rt.state.doc().title, "Monthly Budget");
    // Swiping back closes it too.
    w.trackpad("row-of-trip", &[(-30.0, 0.0); 4], true);
    w.trackpad("row-of-trip", &[(30.0, 0.0); 4], true);
    assert!(!w.rt.state.swipe.is_open("trip"));
}

#[cfg(unix)]
mod agent {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_table_it_makes_waits_in_the_list_until_opened() {
        let mut w = Window::blank();
        w.keys("mine");
        let made = w
            .agent(
                "create_table",
                json!({"title": "Trip", "header": true, "rows": [
                    ["Item", "Each", "Count", "Total"],
                    ["Hotel", "$120", 3, "=b2*c2"],
                    ["Food", "$45.50", 4, "=b3*c3"],
                    ["Sum", null, null, "=sum(d2:d3"],
                ]}),
            )
            .unwrap();
        assert_eq!(made["results"]["D4"], "$542.00");
        // The person's half-typed cell is as they left it.
        assert_eq!(w.rt.state.input.text, "mine");
        assert_eq!(w.rt.state.docs[0].title, "Trip");
        assert_eq!(w.input("D4"), "");
        let id = &made["id"];
        assert!(w.agent("open_table", json!({"table": id})).is_err());

        w.press(Key::Enter, Mods::default());
        w.agent("open_table", json!({"table": id})).unwrap();
        assert_eq!(w.input("D4"), "=SUM(D2:D3)");
        let read = w
            .agent("read_table", json!({"table": id, "range": "B2:D2"}))
            .unwrap();
        assert_eq!(read["rows"], json!([["$120.00", "3", "$360.00"]]));
        assert_eq!(read["inputs"], json!({"B2": "$120", "D2": "=B2*C2"}));
    }

    #[test]
    fn its_edits_show_at_once_and_undo_one_call_at_a_time() {
        let mut w = Window::blank();
        let id = w.rt.state.doc().id.clone();
        w.agent("update_table", json!({"table": id, "title": "Live"}))
            .unwrap();
        w.agent(
            "write_cells",
            json!({"table": id, "start": "B2", "rows": [[1, true], [null, "=B2/0"]]}),
        )
        .unwrap();
        assert_eq!((w.shown("B2"), w.shown("C2")), ("1".into(), "TRUE".into()));
        assert_eq!(w.shown("C3"), "#DIV/0!");
        w.agent(
            "format_cells",
            json!({"table": id, "range": "B2:C2, D4", "fill": "Green", "bold": true}),
        )
        .unwrap();
        w.agent(
            "format_cells",
            json!({"table": id, "range": "B2", "fill": null}),
        )
        .unwrap();
        let style = |w: &Window, name| w.rt.state.sheet().style(pos(name));
        assert_eq!((style(&w, "B2").fill, style(&w, "B2").bold), (None, true));
        assert!(style(&w, "C2").fill.is_some());
        assert!(style(&w, "D4").bold && !style(&w, "C3").bold);

        w.cmd('z');
        w.cmd('z');
        assert!(!style(&w, "B2").bold && !style(&w, "D4").bold);
        w.cmd('z');
        assert_eq!(w.input("B2"), "");
        // A later save keeps the new name, which the title field must not put back.
        w.click("new");
        assert_eq!(w.rt.state.docs[1].title, "Live");
    }

    #[test]
    fn it_cannot_move_rows_under_a_cell_being_typed() {
        let mut w = Window::blank();
        let id = w.rt.state.doc().id.clone();
        w.agent(
            "update_table",
            json!({"table": id, "title": "Busy", "widths": {"B": 200}}),
        )
        .unwrap();
        assert_eq!(w.rt.state.sheet().width(1), 200.0);
        w.agent(
            "write_cells",
            json!({"table": id, "start": "A1", "rows": [[3], [1], [2], ["=SUM(A1:A3)"]]}),
        )
        .unwrap();
        w.click_cell("C1");
        w.keys("x");
        let insert = json!({"table": id, "at": "1", "count": 2});
        assert!(
            w.agent("insert_rows_or_columns", insert.clone())
                .unwrap_err()
                .contains("typing")
        );
        w.press(Key::Enter, Mods::default());
        assert_eq!(w.input("C1"), "x");

        w.agent("sort_rows", json!({"table": id, "column": "A"}))
            .unwrap();
        assert_eq!((w.input("A1"), w.input("A3")), ("1", "3"));
        assert_eq!(w.input("C3"), "x");
        w.agent("insert_rows_or_columns", insert).unwrap();
        assert_eq!(w.input("A6"), "=SUM(A3:A5)");
        w.agent("delete_rows_or_columns", json!({"table": id, "at": "B"}))
            .unwrap();
        assert_eq!(w.input("B5"), "x");
    }

    #[test]
    fn a_bad_call_says_what_is_wrong_and_changes_nothing() {
        let mut w = Window::blank();
        let id = w.rt.state.doc().id.clone();
        let before = w.rt.state.docs.len();
        for (tool, args, says) in [
            ("read_table", json!({"table": "Nope"}), "list_tables"),
            ("read_table", json!({"table": id, "range": "A1:"}), "range"),
            (
                "write_cells",
                json!({"table": id, "start": "ZZ99999", "rows": [["a"], ["b"], ["c"]]}),
                "past the last cell",
            ),
            (
                "format_cells",
                json!({"table": id, "range": "A2:ZZ100000", "bold": true}),
                "too many",
            ),
            (
                "format_cells",
                json!({"table": id, "range": "A1:J1000, A2001:J3000, A4001:J5000", "bold": true}),
                "too many",
            ),
            (
                "format_cells",
                json!({"table": id, "range": "A1, A3:", "bold": true}),
                "\"A3:\" isn’t a range",
            ),
            (
                "format_cells",
                json!({"table": id, "range": "A1", "colour": "Red"}),
                "colour",
            ),
            (
                "delete_rows_or_columns",
                json!({"table": id, "at": "0"}),
                "no row 0",
            ),
        ] {
            let error = w.agent(tool, args).unwrap_err();
            assert!(error.contains(says), "{tool}: {error}");
        }
        assert_eq!(w.rt.state.docs.len(), before);
        assert!(w.rt.state.sheet().cells().is_empty());
        assert!(w.rt.state.doc().undo.is_empty());
    }

    #[test]
    fn edits_to_a_table_off_screen_are_saved() {
        let dir = std::env::temp_dir().join(format!("tables-agent-{}", std::process::id()));
        let path = dir.join("prefs.json");
        let mut app = App::with(Prefs::at(&path));
        let (open, other) = (app.docs[0].id.clone(), app.docs[2].id.clone());
        let mut tx = rune::Tx::default();
        for (table, text) in [(&other, "theirs"), (&open, "ours")] {
            let args = json!({"table": table, "start": "H90", "rows": [[text]]});
            crate::agent::call(&mut app, "write_cells", args, &mut tx).unwrap();
        }
        assert_eq!(app.doc().id, open);
        app.save();
        let docs = store::load(&Prefs::at(&path)).unwrap();
        let input = |id: &str| {
            let doc = docs.iter().find(|d| d.id == id).unwrap();
            doc.sheet.input(pos("H90")).to_string()
        };
        assert_eq!(
            (input(&other), input(&open)),
            ("theirs".into(), "ours".into())
        );
        std::fs::remove_dir_all(&dir).ok();
    }
}

#[cfg(unix)]
#[test]
fn a_press_connects_an_installed_app_and_another_disconnects_it() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let home = std::env::temp_dir().join(format!("tables-connect-{}", std::process::id()));
    std::fs::remove_dir_all(&home).ok();
    let plist = |app: &str, id: &str| {
        let dir = home.join("Applications").join(app).join("Contents");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Info.plist"), format!("<string>{id}</string>")).unwrap();
    };
    plist("Claude.app", "com.anthropic.claudefordesktop");
    plist("ChatGPT.app", "com.openai.chat");

    // A linked settings file that only its owner can read.
    let (settings, kept) = (
        home.join("Library/Application Support/Claude/claude_desktop_config.json"),
        home.join("dotfiles.json"),
    );
    std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
    std::fs::write(&kept, "{}").unwrap();
    std::fs::set_permissions(&kept, PermissionsExt::from_mode(0o600)).unwrap();
    symlink(&kept, &settings).unwrap();

    let mut w = Window::open();
    let apps = vec![home.join("Applications")];
    let connect = crate::connect::Connect::new(home.clone(), apps, "/Apps/Tables".into());
    w.rt.update(|app, _| app.connect = connect);
    w.rt.update(|app, tx| {
        app.command("agents", tx);
    });
    w.frames(3);
    assert!(
        w.rt.find("connect-ChatGPT").is_none(),
        "the older app has no servers"
    );

    w.click("connect-Claude");
    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&kept).unwrap()).unwrap();
    assert_eq!(
        saved["mcpServers"]["tables"],
        serde_json::json!({"command": "/Apps/Tables", "args": ["mcp"]})
    );
    assert!(settings.is_symlink());
    let mode = std::fs::metadata(&kept).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);

    w.frames(40);
    w.click("connect-Claude");
    assert!(!std::fs::read_to_string(&kept).unwrap().contains("Tables"));
    std::fs::remove_dir_all(&home).ok();
}

#[test]
fn appearance_is_system_until_picked_and_then_it_sticks() {
    use crate::settings::Appearance;
    // The test window's system appearance is light.
    let mut w = Window::open();
    assert_eq!(w.rt.state.appearance, Appearance::System);
    assert_eq!(Appearance::load(&w.rt.state.prefs), Appearance::System);

    // The Settings command opens its window (headless keeps the handle).
    w.rt.update(|app, tx| {
        app.command("settings", tx);
    });
    w.frames(2);
    assert!(w.rt.state.settings_window.is_some());

    w.rt.update(|app, tx| crate::settings::apply(app, Appearance::Dark, tx));
    w.frames(2);
    assert_eq!(w.rt.state.appearance, Appearance::Dark);
    // Dark even though the system is light, and kept in prefs for the next launch.
    assert!(crate::theme::theme(w.rt.state.appearance.dark(false)).dark);
    assert_eq!(Appearance::load(&w.rt.state.prefs), Appearance::Dark);

    w.rt.update(|app, tx| crate::settings::apply(app, Appearance::Light, tx));
    assert_eq!(Appearance::load(&w.rt.state.prefs), Appearance::Light);
}

#[cfg(all(not(target_arch = "wasm32"), feature = "workbooks"))]
#[test]
fn opening_a_workbook_gives_each_sheet_its_own_table() {
    let mut w = Window::open();
    let before = w.rt.state.docs.len();
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sample.xlsx");
    w.rt.update(|app, tx| app.open_path(&path, tx));
    w.frames(2);
    assert_eq!(w.rt.state.docs.len(), before + 2);
    assert_eq!(w.rt.state.doc().title, "sample – Data Sheet");
    assert_eq!(w.input("A2"), "42");
    assert_eq!(w.input("B3"), "=SUM(A2:B2)");
    assert!(w.rt.state.docs.iter().any(|d| d.title == "sample – Second"));
}

#[cfg(all(not(target_arch = "wasm32"), feature = "workbooks"))]
#[test]
fn workbook_sheets_group_select_and_delete_together() {
    let mut w = Window::open();
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sample.xlsx");
    w.rt.update(|app, tx| app.open_path(&path, tx));
    w.frames(2);
    // Under one header naming their file.
    assert!(w.rt.find("group-sample").is_some());
    let (first, second) = (w.rt.state.docs[0].id.clone(), w.rt.state.docs[1].id.clone());
    assert_eq!(w.rt.state.doc().group.as_deref(), Some("sample"));
    let before = w.rt.state.docs.len();

    // The header folds and unfolds its sheets.
    w.click("group-sample");
    assert!(w.rt.state.collapsed_groups.contains(&"sample".to_string()));
    assert!(w.rt.find(&format!("table-{first}")).is_none());
    w.click("group-sample");
    assert!(w.rt.state.collapsed_groups.is_empty());
    assert!(w.rt.find(&format!("table-{first}")).is_some());

    // Selecting the second sheet checks it, counts it on the header, and
    // raises the batch pill; ⌫ deletes it to Recently Deleted, ⌘Z restores.
    w.rt.update(|app, _| app.toggle_table(&second.clone()));
    w.frames(2);
    assert_eq!(w.rt.state.selected_tables.as_slice(), [second.as_str()]);
    assert!(w.rt.find(&format!("selected-{second}")).is_some());
    assert!(w.rt.find("group-selected-sample").is_some());
    assert!(w.rt.find("selection-pill").is_some());
    w.press(Key::Delete, Mods::NONE);
    assert_eq!(w.rt.state.docs.len(), before - 1);
    assert!(w.rt.state.selected_tables.is_empty());
    assert!(w.rt.state.deleted.iter().any(|g| g.doc.id == second));
    assert!(w.rt.find("selection-pill").is_none());
    w.cmd('z');
    assert_eq!(w.rt.state.docs.len(), before);
    assert!(w.rt.state.docs.iter().any(|d| d.id == second));

    // ⌘↓ opens the next table; ⇧⌘↓ extends the selection; Esc clears it.
    w.press(Key::Down, Mods::CMD);
    assert_eq!(w.rt.state.doc().id, second);
    assert_eq!(w.rt.state.selected_tables.as_slice(), [second.as_str()]);
    let mut event = KeyEvent::from(Key::Down);
    event.mods.cmd = true;
    event.mods.shift = true;
    w.rt.key(event);
    w.frames(1);
    assert_eq!(w.rt.state.selected_tables.len(), 2);
    assert!(w.rt.state.selected_tables.contains(&second));
    w.press(Key::Escape, Mods::NONE);
    assert!(w.rt.state.selected_tables.is_empty());

    // ⌘A with a selection selects every visible table instead of every cell.
    w.rt.update(|app, _| app.toggle_table(&first.clone()));
    w.cmd('a');
    assert_eq!(w.rt.state.selected_tables, w.rt.state.visible_table_ids());
    w.press(Key::Escape, Mods::NONE);
    assert!(w.rt.state.selected_tables.is_empty());
}

#[cfg(all(not(target_arch = "wasm32"), feature = "workbooks"))]
#[test]
fn opening_a_workbook_does_not_save_until_cmd_s() {
    let mut w = Window::open();
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sample.xlsx");
    w.rt.update(|app, tx| app.open_path(&path, tx));
    w.frames(2);
    let (first, second) = (w.rt.state.docs[0].id.clone(), w.rt.state.docs[1].id.clone());
    // Just opened: unsaved, dotted on the sheet and its group — and edits
    // before the first save do not change that.
    assert!(w.rt.state.doc().unsaved_import);
    assert!(w.rt.find(&format!("unsaved-{first}")).is_some());
    assert!(w.rt.find("group-unsaved-sample").is_some());
    w.rt.update(|app, tx| app.change(tx, |s| s.enter(pos("A2"), "43")));
    assert!(w.rt.state.doc().unsaved_import);

    // ⌘S saves the whole workbook group into Tables and clears the dots.
    w.cmd('s');
    w.frames(1);
    assert!(!w.rt.state.doc().unsaved_import);
    assert!(
        !w.rt
            .state
            .docs
            .iter()
            .find(|d| d.id == second)
            .expect("second sheet")
            .unsaved_import
    );
    assert!(w.rt.find(&format!("unsaved-{first}")).is_none());
    assert!(w.rt.find("group-unsaved-sample").is_none());
}

#[cfg(all(not(target_arch = "wasm32"), feature = "workbooks"))]
#[test]
fn unsaved_imports_vanish_on_relaunch_saved_ones_stay() {
    let dir = std::env::temp_dir().join(format!("tables-unsaved-{}", std::process::id()));
    let path = dir.join("prefs.json");
    std::fs::create_dir_all(&dir).unwrap();
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mut tx = rune::Tx::default();
    let mut app = App::with(Prefs::at(&path));
    app.open_path(&fixtures.join("sample.xlsx"), &mut tx);
    app.open_path(&fixtures.join("sample.csv"), &mut tx);
    assert!(app.docs.iter().any(|d| d.title == "sample – Data Sheet"));
    // Even a flush attempt writes nothing for unsaved imports.
    app.poll(0.0, &mut tx);
    app.save();
    // ⌘S saves only the open table here (the CSV, its own group of one).
    app.explicit_save(&mut tx);

    let app = App::with(Prefs::at(&path));
    assert!(
        app.docs.iter().any(|d| d.title == "sample"),
        "the saved CSV table stays"
    );
    assert!(
        !app.docs.iter().any(|d| d.title.starts_with("sample –")),
        "the unsaved workbook sheets are gone"
    );
    assert!(app.docs.iter().all(|d| !d.unsaved_import));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn sheets_imported_before_groups_adopt_their_title_prefix() {
    // Tables saved by the earlier import have "Book – Sheet" titles and no
    // group: two sharing a prefix load as one workbook, clean.
    let dir = std::env::temp_dir().join(format!("tables-groups-{}", std::process::id()));
    let path = dir.join("prefs.json");
    std::fs::create_dir_all(&dir).unwrap();
    let sheet = |text: &str| {
        let mut s = crate::engine::Sheet::default();
        s.enter(pos("A1"), text);
        s
    };
    let docs = vec![
        Doc::new("1".into(), "Book – One".into(), 2, sheet("a")),
        Doc::new("2".into(), "Book – Two".into(), 1, sheet("b")),
        Doc::new("3".into(), "Solo – Only".into(), 0, sheet("c")),
    ];
    let mut prefs = Prefs::at(&path);
    for doc in &docs {
        store::save(&mut prefs, doc);
    }
    store::save_ids(&mut prefs, &docs);
    let app = App::with(Prefs::at(&path));
    let group = |title: &str| {
        app.docs
            .iter()
            .find(|d| d.title == title)
            .and_then(|d| d.group.as_deref())
    };
    assert_eq!(group("Book – One"), Some("Book"));
    assert_eq!(group("Book – Two"), Some("Book"));
    // A lone "A – B" title is somebody's table name, not a workbook.
    assert_eq!(group("Solo – Only"), None);
    std::fs::remove_dir_all(&dir).ok();
}

#[cfg(all(not(target_arch = "wasm32"), feature = "workbooks"))]
#[test]
fn deleted_tables_select_recover_and_purge_together() {
    let mut w = Window::open();
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sample.xlsx");
    w.rt.update(|app, tx| app.open_path(&path, tx));
    w.frames(2);
    let (first, second) = (w.rt.state.docs[0].id.clone(), w.rt.state.docs[1].id.clone());
    let before = w.rt.state.docs.len();
    // Save the import so the deletions below are ordinary tables, then
    // select both sheets and delete them together.
    w.cmd('s');
    w.rt.update(|app, _| {
        app.toggle_table(&second.clone());
        app.toggle_table(&first.clone());
    });
    w.press(Key::Delete, Mods::NONE);
    assert_eq!(w.rt.state.docs.len(), before - 2);
    assert!(w.rt.state.deleted.iter().any(|g| g.doc.id == first));
    assert!(w.rt.state.deleted.iter().any(|g| g.doc.id == second));

    // In Recently Deleted the same selection machinery applies: ⌘A takes
    // every visible deleted table, and the pill recovers them together.
    w.rt.update(|app, tx| {
        app.command("deleted", tx);
    });
    w.frames(2);
    assert!(w.rt.state.showing_deleted);
    w.rt.update(|app, _| app.toggle_table(&second.clone()));
    w.frames(1);
    assert!(w.rt.find("selection-pill").is_some());
    assert!(w.rt.find("recover-selected").is_some());
    w.cmd('a');
    assert_eq!(w.rt.state.selected_tables.len(), 2);
    w.click("recover-selected");
    assert!(w.rt.state.docs.iter().any(|d| d.id == first));
    assert!(w.rt.state.docs.iter().any(|d| d.id == second));
    assert!(w.rt.state.selected_tables.is_empty());

    // Deleting them again and pressing ⌫ there purges both for good
    // (headless, where no confirmation dialog can show).
    w.rt.update(|app, _| {
        app.toggle_table(&second.clone());
        app.toggle_table(&first.clone());
    });
    w.press(Key::Delete, Mods::NONE);
    w.rt.update(|app, tx| {
        app.command("deleted", tx);
    });
    w.rt.update(|app, _| {
        app.toggle_table(&second.clone());
        app.toggle_table(&first.clone());
    });
    w.press(Key::Delete, Mods::NONE);
    assert!(w.rt.state.deleted.is_empty());
    assert!(!w.rt.state.docs.iter().any(|d| d.id == first));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn opening_an_excel_csv_puts_commas_between_columns() {
    use crate::engine::{Format, Value};
    let mut w = Window::open();
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sample.csv");
    w.rt.update(|app, tx| app.open_path(&path, tx));
    w.frames(2);
    assert_eq!(w.rt.state.doc().title, "sample");
    assert!(w.rt.state.sheet().header);
    // Commas split columns; quoted commas and quotes stay inside their cell.
    assert_eq!(w.input("A2"), "Doe, Jane");
    assert_eq!(w.input("D2"), "said \"hi\"");
    assert_eq!(w.input("A3"), "Smith, John");
    // The grouped number and the date are values, not text.
    assert_eq!(w.rt.state.calc.value(pos("B2")), Value::Num(1200.0));
    assert_eq!(w.rt.state.sheet().style(pos("C2")).format, Format::Date);
    assert_eq!(
        w.rt.state.calc.value(pos("C2")),
        Value::Num(crate::engine::date::serial(2024, 1, 2))
    );
    assert_eq!(w.rt.state.calc.value(pos("B3")), Value::Num(3.5));

    // The older Excel flavour: semicolons, Windows-1252 accents intact.
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sample-ansi.csv");
    w.rt.update(|app, tx| app.open_path(&path, tx));
    w.frames(2);
    assert_eq!(w.rt.state.doc().title, "sample-ansi");
    assert_eq!(w.input("A2"), "José");
    assert_eq!(w.input("A3"), "María");
    assert_eq!(w.rt.state.calc.value(pos("B2")), Value::Num(250.0));
    assert_eq!(w.rt.state.calc.value(pos("B3")), Value::Num(1000.0));
}

fn cmd_shift(w: &mut Window, c: char) {
    let mut event = KeyEvent::from(Key::Command(c));
    event.mods.cmd = true;
    event.mods.shift = true;
    w.rt.key(event);
    w.frames(1);
}

#[test]
fn excel_stamp_and_copy_keys() {
    use crate::engine::{Format, Value};
    let mut w = Window::blank();
    // ⌘/ is the sidebar too (⌘\ has always been).
    assert!(w.rt.state.sidebar);
    w.cmd('/');
    assert!(!w.rt.state.sidebar);
    w.cmd('/');
    assert!(w.rt.state.sidebar);

    // ⌘; stamps today as a date; ⌘⇧; stamps the current timestamp.
    w.cmd(';');
    assert_eq!(w.rt.state.sheet().style(pos("A1")).format, Format::Date);
    assert_eq!(
        w.rt.state.calc.value(pos("A1")),
        Value::Num(crate::app::today_serial())
    );
    cmd_shift(&mut w, ':');
    let Value::Num(stamp) = w.rt.state.calc.value(pos("A1")) else {
        panic!("timestamp should be a number");
    };
    assert!(stamp >= crate::app::today_serial() && stamp <= crate::app::now_serial() + 1.0);

    // ⌘' copies the cell above, shifting a formula's references down a row.
    w.rt.update(|app, tx| {
        app.change(tx, |s| {
            s.enter(pos("A1"), "=B1");
            s.enter(pos("A2"), "");
        });
    });
    w.click_cell("A2");
    w.cmd('\'');
    assert_eq!(w.input("A2"), "=B2");
}

#[test]
fn find_steps_through_matches_in_the_open_sheet() {
    let mut w = Window::blank();
    w.keys("Rent\t120\nUtilities\t85\nrent deposit\t45\n");
    // ⌘F opens the bar and puts the caret in its field.
    w.cmd('f');
    w.frames(2);
    assert_eq!(w.rt.state.popover, Some(crate::app::Popover::Find));
    assert!(w.rt.find("find-panel").is_some());
    w.keys("rent");
    w.frames(2);
    assert_eq!(
        w.rt.state.find_matches,
        [pos("A1"), pos("A3")],
        "case-insensitive substring over displayed values"
    );
    assert!(w.rt.find("find-0").is_some());

    // ⌘G steps forward (wrapping), ⇧⌘G back; Enter in the field steps too.
    w.cmd('g');
    assert_eq!(w.selected(), "A1");
    w.cmd('g');
    assert_eq!(w.selected(), "A3");
    w.cmd('g');
    assert_eq!(w.selected(), "A1", "wraps around");
    let mut event = KeyEvent::from(Key::Command('g'));
    event.mods.cmd = true;
    event.mods.shift = true;
    w.rt.key(event);
    w.frames(1);
    assert_eq!(w.selected(), "A3", "shift steps back");
    w.press(Key::Enter, Mods::NONE);
    assert_eq!(w.selected(), "A1", "Enter in the field steps forward");

    // Options: case-sensitive "RENT" finds nothing; whole-cell "Rent" one.
    w.rt.update(|app, _| {
        app.find.text = "RENT".into();
        app.find_case = true;
        app.refind();
    });
    assert!(w.rt.state.find_matches.is_empty());
    w.rt.update(|app, _| {
        app.find.text = "Rent".into();
        app.find_whole = true;
        app.refind();
    });
    assert_eq!(w.rt.state.find_matches, [pos("A1")]);

    // Formulas mode searches input text, not displayed results.
    w.rt.update(|app, tx| {
        app.change(tx, |s| s.enter(pos("A1"), "=SUM(B1:B2)"));
        app.find_whole = false;
        app.find.text = "SUM".into();
        app.find_case = false;
        app.find_formulas = true;
        app.refind();
    });
    assert_eq!(w.rt.state.find_matches, [pos("A1")]);
    w.rt.update(|app, _| {
        app.find_formulas = false;
        app.refind();
    });
    assert!(w.rt.state.find_matches.is_empty(), "205 is not SUM");

    // Esc closes the bar; highlights go with it.
    w.press(Key::Escape, Mods::NONE);
    assert_eq!(w.rt.state.popover, None);
    assert!(w.rt.find("find-panel").is_none());
}

#[test]
fn zoom_steps_and_resets_from_the_keyboard() {
    let mut w = Window::blank();
    assert_eq!(w.rt.state.zoom, 1.0);
    w.cmd('+');
    assert_eq!(w.rt.state.zoom, 1.1);
    w.cmd('=');
    assert_eq!(w.rt.state.zoom, 1.25);
    // The grid still renders and answers at the new zoom.
    w.frames(2);
    assert!(w.rt.find("zoom").is_some());
    w.cmd('-');
    assert_eq!(w.rt.state.zoom, 1.1);
    w.cmd('+');
    w.cmd('+');
    w.cmd('+');
    assert_eq!(w.rt.state.zoom, 1.75);
    w.cmd('0');
    assert_eq!(w.rt.state.zoom, 1.0);
    // Clicking the percentage in the formula bar resets too.
    w.cmd('+');
    w.click("zoom");
    assert_eq!(w.rt.state.zoom, 1.0);
}

#[test]
fn sidebar_visibility_and_zoom_survive_a_relaunch() {
    let dir = std::env::temp_dir().join(format!("tables-prefs-{}", std::process::id()));
    let path = dir.join("prefs.json");
    std::fs::create_dir_all(&dir).unwrap();
    let mut tx = rune::Tx::default();
    let mut app = App::with(Prefs::at(&path));
    assert!(app.sidebar);
    assert_eq!(app.zoom, 1.0);
    app.sidebar = false;
    app.zoom_in();
    app.zoom_in();
    app.poll(0.0, &mut tx);
    let app = App::with(Prefs::at(&path));
    assert!(!app.sidebar, "hidden sidebar stays hidden");
    assert_eq!(app.zoom, 1.25, "zoom is remembered too");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn excel_format_and_total_keys() {
    use crate::engine::Format;
    let mut w = Window::blank();
    w.keys("12\n");
    w.click_cell("A1");
    cmd_shift(&mut w, '$');
    assert_eq!(w.rt.state.sheet().style(pos("A1")).format, Format::Currency);
    cmd_shift(&mut w, '%');
    assert_eq!(w.rt.state.sheet().style(pos("A1")).format, Format::Percent);
    cmd_shift(&mut w, '#');
    assert_eq!(w.rt.state.sheet().style(pos("A1")).format, Format::Date);

    // ⌘T inserts the total under a selection of numbers.
    let mut w = Window::blank();
    w.keys("1\n2\n");
    w.drag(w.at("A1"), w.at("A2"));
    w.cmd('t');
    assert_eq!(w.input("A1"), "1");
    assert_eq!(w.input("A3"), "=SUM(A1:A2)");
}

fn ctrl_key(w: &mut Window, key: Key, shift: bool) {
    let mut event = KeyEvent::from(key);
    event.mods.ctrl = true;
    event.mods.shift = shift;
    w.rt.key(event);
    w.frames(1);
}

#[test]
fn filter_by_selected_value_hides_other_rows() {
    let mut w = Window::blank();
    w.keys("Item\tNote\tAmount\nRent\tOffice\t120\nUtilities\tElectric\t85\nRent\tStorage\t45\n");
    w.rt.update(|app, tx| app.change(tx, |s| s.header = true));
    w.click_cell("B2");
    w.rt.update(|app, tx| app.filter_by_selected(tx));
    w.frames(2);
    let sheet = w.rt.state.sheet();
    assert!(!sheet.is_hidden(1), "Office row shows");
    assert!(sheet.is_hidden(2), "Electric row hides");
    assert!(sheet.is_hidden(3), "Storage row hides");
    // The gutter compresses: hidden rows draw no number.
    assert!(w.rt.find("row-1").is_some());
    assert!(w.rt.find("row-2").is_none());
    assert!(
        w.rt.find("filter-chip-x-1").is_some(),
        "the criteria chip shows"
    );

    // The chip clears just this column; ⌘⇧L then toggles mode off entirely.
    w.click("filter-chip-x-1");
    assert!(w.rt.state.sheet().hidden_rows.is_empty());
    assert!(w.rt.state.doc().filter_mode, "arrows stay after chip clear");
    cmd_shift(&mut w, 'l');
    assert!(!w.rt.state.doc().filter_mode);
}

#[test]
fn filter_dropdown_unchecks_values_and_applies() {
    let mut w = Window::blank();
    w.keys("Item\tNote\tAmount\nRent\tOffice\t120\nUtilities\tElectric\t85\nRent\tStorage\t45\n");
    w.rt.update(|app, tx| app.change(tx, |s| s.header = true));
    // ⌘⇧L turns the funnels on without hiding anything.
    cmd_shift(&mut w, 'l');
    assert!(w.rt.state.doc().filter_mode);
    assert!(w.rt.state.sheet().hidden_rows.is_empty());
    assert!(w.rt.find("filter-1").is_some(), "funnel on column B");

    w.rt.update(|app, _| app.open_filter_dropdown(1));
    w.frames(2);
    assert_eq!(w.rt.state.popover, Some(crate::app::Popover::Filter(1)));
    // Distinct values are Electric, Office, Storage (alphabetical): the
    // first checklist row is Electric; untick it and OK.
    assert!(w.rt.find("filter-value-1-0").is_some());
    w.click("filter-value-1-0");
    assert!(!w.rt.state.filter_pending.iter().any(|v| v == "Electric"));
    w.click("filter-ok");
    let sheet = w.rt.state.sheet();
    assert!(sheet.is_hidden(2), "Electric row hides");
    assert!(!sheet.is_hidden(1) && !sheet.is_hidden(3));
    assert_eq!(
        w.rt.state.doc().filters.get(&1).map(|v| v.len()),
        Some(2),
        "Office and Storage stay ticked"
    );

    // Reopening ticks the saved criteria; Esc discards without applying.
    w.rt.update(|app, _| app.open_filter_dropdown(1));
    w.frames(1);
    assert!(w.rt.state.filter_pending.iter().any(|v| v == "Office"));
    w.press(Key::Escape, Mods::NONE);
    assert_eq!(w.rt.state.popover, None);
}

#[test]
fn ctrl_arrows_extend_and_ctrl_minus_plus_shift_cells() {
    let mut w = Window::blank();
    w.keys("1\t2\t3\n4\t5\t6\n7\t8\t9\n");
    // ⌃⇧↓ extends the selection to the edge of the filled run.
    w.click_cell("A1");
    ctrl_key(&mut w, Key::Down, true);
    assert_eq!(w.selected(), "A1:A3");
    ctrl_key(&mut w, Key::Right, true);
    assert_eq!(w.selected(), "A1:C3");

    // ⌃− on a partial selection opens the picker; OK (up) pulls cells up.
    w.click_cell("B2");
    ctrl_key(&mut w, Key::Text("-".to_string()), false);
    assert_eq!(w.rt.state.popover, Some(crate::app::Popover::ShiftDelete));
    w.click("shift-ok");
    assert_eq!(w.input("B2"), "8");
    assert_eq!(w.input("B3"), "");
    assert_eq!(w.input("A2"), "4", "other columns untouched");

    // ⌃+ on a single cell opens the insert picker; OK (down) pushes down.
    w.click_cell("B2");
    ctrl_key(&mut w, Key::Text("+".to_string()), false);
    assert_eq!(w.rt.state.popover, Some(crate::app::Popover::ShiftInsert));
    w.click("shift-ok");
    assert_eq!(w.input("B2"), "");
    assert_eq!(w.input("B3"), "8");

    // ⌃− on a whole selected row deletes the row outright (no picker).
    w.rt.update(|app, _| {
        app.select(pos("A2"), crate::engine::Pos::new(25, 1));
    });
    ctrl_key(&mut w, Key::Text("-".to_string()), false);
    assert_eq!(w.rt.state.popover, None, "whole rows need no picker");
    assert_eq!(w.input("A2"), "7", "row 3 became row 2");
}

#[test]
fn print_panel_opens_with_cmd_p() {
    let mut w = Window::blank();
    w.keys("Item\tNote\nRent\tOffice\n");
    w.cmd('p');
    w.frames(2);
    assert_eq!(w.rt.state.popover, Some(crate::app::Popover::Print));
    assert!(w.rt.find("print-panel").is_some());
    assert!(w.rt.find("print-go").is_some());
    assert!(w.rt.find("print-save-pdf").is_some());
    // Printing headless submits nowhere but must not panic and closes the panel.
    w.click("print-go");
    assert_eq!(w.rt.state.popover, None);
}
