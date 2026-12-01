//! Resizing the main window by its edges on Linux, where it has no system title bar.
//!
//! Tauri lets a window without a title bar be resized from a band along its edges: a press there
//! goes to the window manager as the start of a resize, and the page never sees it
//! (`undecorated_resizing.rs` in tauri-runtime-wry). It makes that band 5 × the display scale
//! wide, in GTK's units, which the scale has already been applied to. At 200% the band is 20
//! screen pixels instead of 10, and along the top it covers the icons of the window buttons the
//! app draws (`src/app/window-chrome/window-controls.tsx`): pressing minimize, maximize or close on
//! its icon starts a resize that goes nowhere, and the button never hears of it. A maximized
//! window has no band, which is why restore kept working.
//!
//! PathKeep takes the press and the pointer's moves first. GTK emits a widget's `event` signal
//! before the `button-press-event` and `motion-notify-event` handlers Tauri connects to the
//! webview, so the handler here decides:
//! - Within 5 GTK units of an edge, inside the window, it does what Tauri would: a press starts
//!   the resize, a move shows the resize cursor, and the page doesn't get the event.
//! - Anywhere else it holds Tauri's handlers back for that one event, and the page gets it.
//!
//! A double click is two presses and then a third event, GTK's double press, which goes to the
//! same `button-press-event` handlers (a triple click adds a triple press). Tauri's handler
//! takes it for a press like any other, so all three are decided here: left to Tauri, the
//! double press on the title strip inside Tauri's band started a resize, and the double click
//! the page had just seen didn't maximize the window.
//!
//! tao, under Tauri, connects the same band, at the same width, to the window itself
//! (`event_loop.rs` in tao): it decides an event the page passes on to the window. And an event
//! can arrive in a GDK window other than the webview's own. The window gets the same handler as
//! the webview, and the position is traced from wherever the event arrived, so neither band is
//! wider than 5 units. On Devin's Kubuntu at 200%, with only the webview's own events decided,
//! the pointer showed the resize cursor 19 screen pixels below the top and a double click there
//! didn't maximize; the KDE test machine never showed it. Each left press inside the wide band is
//! logged with what was decided, so a failure there can be traced.
//!
//! The band is Tauri's when the window is maximized or has a title bar: none, as before. Touch
//! is left to Tauri and tao, so a touch is still taken within 5 × the scale of an edge.
//!
//! Responsibilities: that band. Not responsible for: moving the window
//! (`src/app/window-chrome/drag.ts`) or the buttons.
//!
//! Failure modes: a handler held back and never let go (each next event lets it go first); an
//! event whose position can't be traced up to the window's own surface (left to Tauri and tao,
//! as before).

use std::{cell::Cell, rc::Rc};

use gtk::{
    gdk,
    glib::{self, gobject_ffi, subclass::signal::SignalId, translate::IntoGlib},
    prelude::*,
};

/// The band's width in GTK's units: Tauri's own `BORDERLESS_RESIZE_INSET`, without the second
/// multiplication by the display scale.
const BAND: i32 = 5;

/// Fits the band to the main window's webview once it exists.
pub(crate) fn attach<R: tauri::Runtime>(window: &tauri::WebviewWindow<R>) {
    let attached = window.with_webview(|webview| take_edges(&webview.inner()));
    if let Err(error) = attached {
        log::warn!("window edges: {error}");
    }
}

fn take_edges(webview: &webkit2gtk::WebView) {
    let Some(window) = webview.toplevel().and_then(|top| top.downcast::<gtk::Window>().ok()) else {
        return;
    };
    guard(webview.upcast_ref(), &window);
    guard(window.upcast_ref(), &window);
}

/// Decides the band for the events `widget` gets: the webview, and the window for an event the
/// page passed on. Both have handlers of the too-wide band connected to them (Tauri's on the
/// webview, tao's on the window), so each gets the same decision first.
fn guard(widget: &gtk::Widget, window: &gtk::Window) {
    let window = window.downgrade();
    // The signal whose handlers are held back for the event in hand, until GTK is done with it.
    let held: Rc<Cell<Option<u32>>> = Rc::default();
    let after = held.clone();
    widget.connect_event(move |widget, event| {
        if let Some(signal) = held.take() {
            hold(widget, signal, false);
        }
        let (pressed, signal) = match event.event_type() {
            gdk::EventType::ButtonPress
            | gdk::EventType::DoubleButtonPress
            | gdk::EventType::TripleButtonPress
                if event.button() == Some(1) =>
            {
                (true, "button-press-event")
            }
            gdk::EventType::MotionNotify => (false, "motion-notify-event"),
            _ => return glib::Propagation::Proceed,
        };
        let Some(window) =
            window.upgrade().filter(|w| !w.is_decorated() && w.is_resizable() && !w.is_maximized())
        else {
            return glib::Propagation::Proceed;
        };
        let (Some((x, y)), Some((root_x, root_y))) =
            (in_window(&window, event), event.root_coords())
        else {
            return glib::Propagation::Proceed;
        };
        let (width, height) = (window.allocated_width(), window.allocated_height());
        let decided = edge(x, y, width, height);
        if pressed && in_wide_band(x, y, width, height, BAND * window.scale_factor()) {
            // Where Tauri's and tao's band would have taken the press: a retest that still fails
            // shows from these lines whether a press got here and what was decided.
            let on = if widget.is::<gtk::Window>() { "window" } else { "webview" };
            log::debug!(
                "window edges: {:?} at {x},{y} of {width}x{height} on the {on}: {}",
                event.event_type(),
                decided.map_or("no resize".to_owned(), |e| format!("resize {e:?}")),
            );
        }
        match decided {
            Some(edge) if pressed => {
                window.begin_resize_drag(edge, 1, root_x as i32, root_y as i32, event.time());
                glib::Propagation::Stop
            }
            Some(edge) => {
                if let Some(own) = event.window() {
                    own.set_cursor(gdk::Cursor::for_display(&own.display(), cursor(edge)).as_ref());
                }
                glib::Propagation::Stop
            }
            None => {
                if !pressed && event.window() == window.window() {
                    // Off the band on the window's own surface: what tao's handler did there.
                    if let Some(own) = event.window() {
                        own.set_cursor(None);
                    }
                }
                if let Some(id) = SignalId::lookup(signal, gtk::Widget::static_type()) {
                    let id = id.into_glib();
                    hold(widget, id, true);
                    held.set(Some(id));
                }
                glib::Propagation::Proceed
            }
        }
    });
    widget.connect_event_after(move |widget, _| {
        if let Some(signal) = after.take() {
            hold(widget, signal, false);
        }
    });
}

/// Where `event` is in the window's own units: from the GDK window it arrived in, up through its
/// parents to the window's.
fn in_window(window: &gtk::Window, event: &gdk::Event) -> Option<(i32, i32)> {
    let top = window.window()?;
    let mut at = event.window()?;
    let (mut x, mut y) = event.coords()?;
    while at != top {
        (x, y) = at.coords_to_parent(x, y);
        at = at.parent()?;
    }
    Some((x as i32, y as i32))
}

/// The edge `(x, y)` is on, in the window's own units: within [`BAND`] of it and inside the
/// window. A point outside is on no edge (Tauri's test counts it as on the edge it is beyond).
fn edge(x: i32, y: i32, width: i32, height: i32) -> Option<gdk::WindowEdge> {
    if x < 0 || y < 0 || x >= width || y >= height {
        return None;
    }
    let (left, right) = (x < BAND, x >= width - BAND);
    let (top, bottom) = (y < BAND, y >= height - BAND);
    Some(match (left, right, top, bottom) {
        (true, _, true, _) => gdk::WindowEdge::NorthWest,
        (_, true, true, _) => gdk::WindowEdge::NorthEast,
        (true, _, _, true) => gdk::WindowEdge::SouthWest,
        (_, true, _, true) => gdk::WindowEdge::SouthEast,
        (true, ..) => gdk::WindowEdge::West,
        (_, true, ..) => gdk::WindowEdge::East,
        (_, _, true, _) => gdk::WindowEdge::North,
        (_, _, _, true) => gdk::WindowEdge::South,
        _ => return None,
    })
}

/// Within `wide` of an edge, inside the window: the band Tauri and tao would use.
fn in_wide_band(x: i32, y: i32, width: i32, height: i32, wide: i32) -> bool {
    (0..width).contains(&x)
        && (0..height).contains(&y)
        && (x < wide || y < wide || x >= width - wide || y >= height - wide)
}

fn cursor(edge: gdk::WindowEdge) -> gdk::CursorType {
    match edge {
        gdk::WindowEdge::NorthWest => gdk::CursorType::TopLeftCorner,
        gdk::WindowEdge::NorthEast => gdk::CursorType::TopRightCorner,
        gdk::WindowEdge::SouthWest => gdk::CursorType::BottomLeftCorner,
        gdk::WindowEdge::SouthEast => gdk::CursorType::BottomRightCorner,
        gdk::WindowEdge::West => gdk::CursorType::LeftSide,
        gdk::WindowEdge::East => gdk::CursorType::RightSide,
        gdk::WindowEdge::North => gdk::CursorType::TopSide,
        _ => gdk::CursorType::BottomSide,
    }
}

/// Holds back (or lets go of) every handler connected to `signal` on `widget`. On the webview:
/// Tauri's band, and for a left press wry's handler of the mouse's back and forward buttons, which
/// ignores it. On the window: tao's band, and tao's reports of the pointer and the buttons, which
/// PathKeep doesn't use. GTK's own handling of the event, which gives the page the press, is not a
/// connected handler.
fn hold(widget: &gtk::Widget, signal: u32, block: bool) {
    let instance = widget.as_ptr() as *mut gobject_ffi::GObject;
    let mask = gobject_ffi::G_SIGNAL_MATCH_ID;
    let (closure, func, data) = (std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
    // SAFETY: `instance` is the live widget this handler was called for, and matching by signal
    // ID alone reads no closure, function or data pointer.
    unsafe {
        if block {
            gobject_ffi::g_signal_handlers_block_matched(
                instance, mask, signal, 0, closure, func, data,
            );
        } else {
            gobject_ffi::g_signal_handlers_unblock_matched(
                instance, mask, signal, 0, closure, func, data,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_band_is_five_units_inside_the_window() {
        let (w, h) = (1080, 760);
        assert_eq!(edge(4, 300, w, h), Some(gdk::WindowEdge::West));
        assert_eq!(edge(5, 300, w, h), None);
        assert_eq!(edge(1075, 4, w, h), Some(gdk::WindowEdge::NorthEast));
        // Where a window button's icon is, below the top 5.
        assert_eq!(edge(1040, 9, w, h), None);
        assert_eq!(edge(500, 759, w, h), Some(gdk::WindowEdge::South));
        // Beyond an edge is on none of them.
        assert_eq!(edge(1200, 300, w, h), None);
        assert_eq!(edge(-3, 300, w, h), None);
    }
}
