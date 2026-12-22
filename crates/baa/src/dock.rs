//! The Dock icon's menu.

use baa_ui::LilBaa;
use baa_web::WebHost;
use gpui::{actions, App, MenuItem};

actions!(baa_app, [DockNewWindow, DockNewIncognito, DockShowLil, DockCloseLil]);

/// Arc's dock menu in baa's terms; lil-baa is Little Arc. macOS adds the
/// window list, Options, Show All Windows, Hide and Quit itself.
pub fn menu<H: WebHost>(cx: &mut App) {
    // A dock click usually comes while baa is inactive, so these arrive as global actions.
    // A new window calls off a quit that was waiting (see `observe_new` in `launch`).
    cx.on_action(|_: &DockNewWindow, cx| {
        cx.activate(true);
        baa_ui::open_window::<H>(false, cx);
    });
    cx.on_action(|_: &DockNewIncognito, cx| {
        cx.activate(true);
        baa_ui::open_window::<H>(true, cx);
    });
    cx.on_action(|_: &DockShowLil, cx| {
        cx.activate(true);
        for w in lil_windows::<H>(cx) {
            w.update(cx, |_, w, _| w.activate_window()).ok();
        }
    });
    cx.on_action(|_: &DockCloseLil, cx| {
        for w in lil_windows::<H>(cx) {
            w.update(cx, |_, w, _| w.remove_window()).ok();
        }
    });
    // Deferred: the new window is not in `cx.windows()` while its view is built.
    cx.observe_new::<LilBaa<H>>(|_, _, cx| cx.defer(set_dock_menu::<H>)).detach();
    cx.on_window_closed(|cx, _| set_dock_menu::<H>(cx)).detach();
    set_dock_menu::<H>(cx);
}

fn lil_windows<H: WebHost>(cx: &App) -> Vec<gpui::AnyWindowHandle> {
    cx.windows().into_iter().filter(|w| w.downcast::<LilBaa<H>>().is_some()).collect()
}

/// Rebuilt whenever a window opens or closes, so the lil-baa items grey out
/// when there are none, as Arc's do.
fn set_dock_menu<H: WebHost>(cx: &mut App) {
    let none = lil_windows::<H>(cx).is_empty();
    cx.set_dock_menu(vec![
        MenuItem::action("New Window", DockNewWindow),
        MenuItem::action("New Incognito Window", DockNewIncognito),
        MenuItem::action("Show lil-baa Windows", DockShowLil).disabled(none),
        MenuItem::action("Close lil-baa Windows", DockCloseLil).disabled(none),
    ]);
}
