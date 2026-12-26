//! The Settings window (⌘,): appearance now, with room for more rows later.
//!
//! The window is a secondary Rune window sharing the main `App` state
//! (`SharedWindowSpec`), so picking an appearance here restyles the main window
//! at once and the choice is kept in prefs under `"appearance"`.

use std::str::FromStr;

use rune::prefs::Prefs;
use rune::tok::motion;
use rune::{ColorScheme, Cx, El, Key, KeyEvent, Tx, WindowOptions, col, el, row, text};

use crate::app::{APP_ID, App};
use crate::theme::{PACE, Theme, font, theme};

/// The prefs key the appearance is stored under.
pub const KEY: &str = "appearance";
/// The shared window's key: Rune windows are keyed, so this also keeps it to one instance.
const WINDOW_KEY: &str = "settings";
const SIZE: (f32, f32) = (460.0, 220.0);

/// How the app follows light and dark: with the system, always light, or always dark.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

impl Appearance {
    pub const ALL: [Appearance; 3] = [Appearance::System, Appearance::Light, Appearance::Dark];

    /// The stored choice, or `System` when nothing (parseable) is stored.
    pub fn load(prefs: &Prefs) -> Self {
        prefs
            .get::<String>(KEY)
            .and_then(|v| v.parse().ok())
            .unwrap_or_default()
    }

    pub fn save(&self, prefs: &mut Prefs) {
        prefs.set(KEY, &self.key().to_string()).ok();
    }

    pub fn key(&self) -> &'static str {
        match self {
            Appearance::System => "system",
            Appearance::Light => "light",
            Appearance::Dark => "dark",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Appearance::System => "System",
            Appearance::Light => "Light",
            Appearance::Dark => "Dark",
        }
    }

    /// Whether the UI is dark under this choice, given the system's own appearance.
    /// Rune shares no resolved-dark query with the view, so the app resolves it itself
    /// and separately tells Rune the scheme so the titlebar and menus agree.
    pub fn dark(&self, system_dark: bool) -> bool {
        match self {
            Appearance::System => system_dark,
            Appearance::Light => false,
            Appearance::Dark => true,
        }
    }
}

impl From<Appearance> for ColorScheme {
    fn from(a: Appearance) -> Self {
        match a {
            Appearance::System => ColorScheme::System,
            Appearance::Light => ColorScheme::Light,
            Appearance::Dark => ColorScheme::Dark,
        }
    }
}

impl From<ColorScheme> for Appearance {
    fn from(s: ColorScheme) -> Self {
        match s {
            ColorScheme::System => Appearance::System,
            ColorScheme::Light => Appearance::Light,
            ColorScheme::Dark => Appearance::Dark,
        }
    }
}

impl FromStr for Appearance {
    type Err = ();
    fn from_str(s: &str) -> Result<Self, ()> {
        match s {
            "system" => Ok(Appearance::System),
            "light" => Ok(Appearance::Light),
            "dark" => Ok(Appearance::Dark),
            _ => Err(()),
        }
    }
}

/// The stored appearance, read before the app (and its prefs) exist, so the very
/// first frame already carries the right scheme instead of flashing the system's.
pub fn initial() -> Appearance {
    Appearance::load(&Prefs::open(APP_ID))
}

/// Makes `appearance` the app's, in prefs and in Rune (this window, and every other
/// window through the app-wide handle), crossfading as System Settings does.
pub fn apply(app: &mut App, appearance: Appearance, tx: &mut Tx) {
    app.appearance = appearance;
    appearance.save(&mut app.prefs);
    tx.set_color_scheme(appearance.into());
    if let Some(handle) = &app.handle {
        handle.set_color_scheme(appearance.into());
    }
    tx.color_motion(motion::CALM);
}

/// Opens the Settings window, or brings it to the front when it is already open.
pub fn open(app: &mut App, tx: &mut Tx) {
    if let Some(window) = &app.settings_window
        && !window.is_closed()
    {
        window.raise();
        window.focus();
        return;
    }
    let spec = rune::SharedWindowSpec::new(WINDOW_KEY, "Settings", SIZE, view)
        .color_scheme(app.appearance.into())
        .options(
            WindowOptions::default()
                .resizable(false)
                .min_size(SIZE)
                .max_size(SIZE),
        )
        .centered()
        .on_key(on_key)
        .on_close(|s: &mut App, _: &mut Tx| s.settings_window = None);
    app.settings_window = Some(tx.open_shared_window(spec));
}

/// Closes the Settings window (Esc). ⌘W and the red button close it natively.
pub fn close(app: &mut App) {
    if let Some(window) = app.settings_window.take() {
        window.close();
    }
}

fn on_key(app: &mut App, ev: &KeyEvent, _: &mut Tx) -> bool {
    if ev.key == Key::Escape {
        close(app);
        true
    } else {
        false
    }
}

pub fn view(app: &App, cx: &mut Cx<App>) -> El {
    let t = theme(app.appearance.dark(cx.system_dark()));
    col()
        .key("settings")
        .role("dialog")
        .label("Settings")
        .w_full()
        .h_full()
        .fill(t.bg)
        .padding(20.0)
        .gap(14.0)
        .on_escape(|s: &mut App, _: &mut Tx| close(s))
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .child(
                    text("Appearance")
                        .font(font(13.0, 500.0))
                        .color(t.text),
                )
                .child(segmented(app, &t)),
        )
        .child(
            text("System follows your Mac’s appearance. Light and Dark apply to the whole app, including the titlebar.")
                .font(font(12.0, 400.0))
                .color(t.muted)
                .wrap(),
        )
        .time_scale(PACE)
}

fn segmented(app: &App, t: &Theme) -> El {
    let (w, h, pad) = (216.0, 28.0, 2.0);
    let seg = (w - 2.0 * pad) / 3.0;
    let idx = Appearance::ALL
        .iter()
        .position(|a| *a == app.appearance)
        .unwrap_or(0);
    let mut segs = row().key("appearance-segments");
    for (i, a) in Appearance::ALL.into_iter().enumerate() {
        let selected = i == idx;
        segs = segs.child(
            el().key(a.label())
                .role("segment")
                .label(a.label())
                .checked(selected)
                .focusable(true)
                .size(seg, h - 2.0 * pad)
                .center()
                .radius(6.0)
                .hover(if selected {
                    rune::Color::TRANSPARENT
                } else {
                    t.hover
                })
                .on_press(move |s: &mut App, tx: &mut Tx| apply(s, a, tx))
                .child(
                    text(a.label())
                        .font(font(13.0, 500.0))
                        .color(if selected { t.text } else { t.muted })
                        .a11y_hidden(),
                ),
        );
    }
    el().key("appearance-segmented")
        .role("segmented")
        .label("Appearance")
        .size(w, h)
        .padding(pad)
        .radius(8.0)
        .fill(t.field)
        .motion(motion::SNAPPY)
        .child(
            el().key("appearance-indicator")
                .size(seg, h - 2.0 * pad)
                .absolute(pad + idx as f32 * seg, pad)
                .radius(6.0)
                .fill(t.panel)
                .shadow(1.0, 3.0, t.shadow)
                .a11y_hidden(),
        )
        .child(segs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appearance_round_trips_through_prefs() {
        let mut prefs = Prefs::memory();
        assert_eq!(Appearance::load(&prefs), Appearance::System);
        for a in Appearance::ALL {
            a.save(&mut prefs);
            assert_eq!(Appearance::load(&prefs), a);
        }
    }

    #[test]
    fn a_stored_value_the_app_did_not_write_means_system() {
        let mut prefs = Prefs::memory();
        prefs.set(KEY, &"sepia".to_string()).unwrap();
        assert_eq!(Appearance::load(&prefs), Appearance::System);
    }

    #[test]
    fn dark_resolves_against_the_system_only_for_system() {
        assert!(Appearance::System.dark(true));
        assert!(!Appearance::System.dark(false));
        assert!(!Appearance::Light.dark(true));
        assert!(Appearance::Dark.dark(false));
        assert!(theme(Appearance::Dark.dark(false)).dark);
        assert!(!theme(Appearance::Light.dark(true)).dark);
    }
}
