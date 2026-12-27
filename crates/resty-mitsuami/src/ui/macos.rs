//! What AppKit sizes otherwise than Mac apps do.

use mitsuami::appkit::objc2::rc::Retained;
use mitsuami::appkit::objc2::runtime::AnyObject;
use mitsuami::appkit::objc2_app_kit::{
    NSControlSize, NSProgressIndicator, NSSplitView, NSSplitViewController, NSSwitch, NSTableView, NSView,
};
use mitsuami::appkit::tweak;
use mitsuami::core::Tweak;
use mitsuami::prelude::*;

/// The narrowest the sidebar gets, and as wide as it opens. AppKit's own minimum cuts it close.
const SIDEBAR_WIDTH: f64 = 210.0;

/// AppKit's regular spinner is 32 points, twice as tall as the text it's beside.
pub fn small_spinner() -> Tweak<Spinner> {
    tweak(|spinner: &NSProgressIndicator| spinner.setControlSize(NSControlSize::Small))
}

/// As System Settings has them.
pub fn small_switch() -> Tweak<Switch> {
    tweak(|switch: &NSSwitch| switch.setControlSize(NSControlSize::Small))
}

/// Runs again once the sidebar is in its window's split view, which is what has a width.
pub fn sidebar_width<T: 'static>() -> Tweak<Sidebar<T>> {
    tweak(|table: &NSTableView| {
        let Some(split) = enclosing_split(table) else { return };
        let Some(delegate) = split.delegate() else { return };
        let delegate: &AnyObject = (*delegate).as_ref();
        if let Some(controller) = delegate.downcast_ref::<NSSplitViewController>()
            && let Some(item) = controller.splitViewItems().firstObject()
        {
            item.setMinimumThickness(SIDEBAR_WIDTH);
        }
    })
}

fn enclosing_split(view: &NSView) -> Option<Retained<NSSplitView>> {
    let mut above = unsafe { view.superview() };
    while let Some(view) = above {
        match view.downcast::<NSSplitView>() {
            Ok(split) => return Some(split),
            Err(view) => above = unsafe { view.superview() },
        }
    }
    None
}
