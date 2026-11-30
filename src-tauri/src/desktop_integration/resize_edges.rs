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
//! The band is Tauri's when the window is maximized or has a title bar: none, as before.
//!
//! Responsibilities: that band. Not responsible for: moving the window
//! (`src/app/window-chrome/drag.ts`) or the buttons.
//!
//! Failure modes: a handler held back and never let go (each next event lets it go first); an
//! event GTK sends to a window other than the webview's (left to Tauri, as before).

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
    // The signal whose handlers are held back for the event in hand, until GTK is done with it.
    let held: Rc<Cell<Option<u32>>> = Rc::default();
    let after = held.clone();
    webview.connect_event(move |webview, event| {
        if let Some(signal) = held.take() {
            hold(webview, signal, false);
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
        let Some(window) = webview
            .toplevel()
            .and_then(|top| top.downcast::<gtk::Window>().ok())
            .filter(|w| !w.is_decorated() && w.is_resizable() && !w.is_maximized())
        else {
            return glib::Propagation::Proceed;
        };
        if event.window() != webview.window() {
            return glib::Propagation::Proceed;
        }
        let (Some((x, y)), Some((root_x, root_y))) = (event.coords(), event.root_coords()) else {
            return glib::Propagation::Proceed;
        };
        let Some((x, y)) = webview.translate_coordinates(&window, x as i32, y as i32) else {
            return glib::Propagation::Proceed;
        };
        match edge(x, y, window.allocated_width(), window.allocated_height()) {
            Some(edge) if pressed => {
                window.begin_resize_drag(edge, 1, root_x as i32, root_y as i32, event.time());
                glib::Propagation::Stop
            }
            Some(edge) => {
                if let Some(own) = webview.window() {
                    own.set_cursor(gdk::Cursor::for_display(&own.display(), cursor(edge)).as_ref());
                }
                glib::Propagation::Stop
            }
            None => {
                if let Some(id) = SignalId::lookup(signal, gtk::Widget::static_type()) {
                    let id = id.into_glib();
                    hold(webview, id, true);
                    held.set(Some(id));
                }
                glib::Propagation::Proceed
            }
        }
    });
    webview.connect_event_after(move |webview, _| {
        if let Some(signal) = after.take() {
            hold(webview, signal, false);
        }
    });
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

/// Holds back (or lets go of) every handler connected to `signal` on the webview: Tauri's band,
/// and for a left press wry's handler of the mouse's back and forward buttons, which ignores it.
/// GTK's own handling of the event, which gives the page the press, is not a connected handler.
fn hold(webview: &webkit2gtk::WebView, signal: u32, block: bool) {
    let instance = webview.as_ptr() as *mut gobject_ffi::GObject;
    let mask = gobject_ffi::G_SIGNAL_MATCH_ID;
    let (closure, func, data) = (std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
    // SAFETY: `instance` is the live webview this handler was called for, and matching by signal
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
