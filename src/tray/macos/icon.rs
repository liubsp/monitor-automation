//! The menu-bar icon.

use super::{from_ns_rect, main_thread, primary_height, runtime::Observer};
use crate::tray::{geometry::Rect, runtime::TrayIcon};
use block2::RcBlock;
use objc2::{rc::Retained, runtime::Bool, sel};
use objc2_app_kit::{
    NSBezierPath, NSCellImagePosition, NSColor, NSEventMask, NSImage, NSStatusBar, NSStatusItem,
    NSVariableStatusItemLength,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

const NAME: &str = "Monitor Automation";

/// The app's icon comes with its bundle, for every window.
pub fn show_app_icon(_window: isize) {}

pub struct MenuBarIcon {
    observer: Retained<Observer>,
    item: Option<Retained<NSStatusItem>>,
}

impl MenuBarIcon {
    /// Prepares the icon without showing it; `TrayIcon::restore` adds it.
    #[must_use]
    pub fn new(observer: Retained<Observer>) -> Self {
        Self {
            observer,
            item: None,
        }
    }
}

impl TrayIcon for MenuBarIcon {
    fn restore(&mut self) -> Result<(), String> {
        if self.item.is_some() {
            return Ok(());
        }
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
        let button = item
            .button(main_thread())
            .ok_or("the menu bar gave the icon no button")?;
        let name = NSString::from_str(NAME);
        let image = image();
        image.setAccessibilityDescription(Some(&name));
        button.setImage(Some(&image));
        button.setImagePosition(NSCellImagePosition::ImageOnly);
        button.setToolTip(Some(&name));
        // SAFETY: the observer has the action's method, and outlives the
        // button, which `remove` takes away with the item.
        unsafe {
            button.setTarget(Some(&self.observer));
            button.setAction(Some(sel!(activated:)));
        }
        button.sendActionOn(NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown);
        self.item = Some(item);
        Ok(())
    }

    /// The menu bar tints the template image itself.
    fn refresh(&mut self) {}

    fn rect(&self) -> Option<Rect> {
        let window = self.item.as_ref()?.button(main_thread())?.window()?;
        Some(from_ns_rect(window.frame(), primary_height()))
    }

    fn remove(&mut self) {
        if let Some(item) = self.item.take() {
            NSStatusBar::systemStatusBar().removeStatusItem(&item);
        }
    }
}

impl Drop for MenuBarIcon {
    fn drop(&mut self) {
        self.remove();
    }
}

/// A monitor on its stand, as the Windows icon draws it.
fn image() -> Retained<NSImage> {
    let draw = RcBlock::new(|_: NSRect| -> Bool {
        NSColor::blackColor().set();
        let rect =
            |x, y, width, height| NSRect::new(NSPoint::new(x, y), NSSize::new(width, height));
        let screen = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(
            rect(1.75, 5.75, 14.5, 9.5),
            2.0,
            2.0,
        );
        screen.setLineWidth(1.5);
        screen.stroke();
        NSBezierPath::fillRect(rect(8.0, 3.0, 2.0, 2.5));
        NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(
            rect(5.0, 2.0, 8.0, 1.5),
            0.75,
            0.75,
        )
        .fill();
        Bool::YES
    });
    let image =
        NSImage::imageWithSize_flipped_drawingHandler(NSSize::new(18.0, 18.0), false, &draw);
    image.setTemplate(true);
    image
}
