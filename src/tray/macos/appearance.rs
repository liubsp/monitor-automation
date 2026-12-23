//! The system's appearance settings: the accent color.

use block2::RcBlock;
use objc2_app_kit::{
    NSAppearance, NSAppearanceName, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSColor,
    NSColorSpace,
};
use std::{cell::Cell, rc::Rc};

/// The accent color in each appearance, as `0xRRGGBB`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AccentShades {
    pub light: u32,
    pub dark: u32,
}

/// The system accent, or `None` when it can't be resolved.
#[must_use]
pub fn accent() -> Option<AccentShades> {
    // SAFETY: the names are constants of AppKit.
    let (light, dark) = unsafe { (NSAppearanceNameAqua, NSAppearanceNameDarkAqua) };
    Some(AccentShades {
        light: accent_in(light)?,
        dark: accent_in(dark)?,
    })
}

fn accent_in(name: &NSAppearanceName) -> Option<u32> {
    let appearance = NSAppearance::appearanceNamed(name)?;
    let resolved = Rc::new(Cell::new(None));
    let result = Rc::clone(&resolved);
    appearance.performAsCurrentDrawingAppearance(&RcBlock::new(move || {
        let color =
            NSColor::controlAccentColor().colorUsingColorSpace(&NSColorSpace::sRGBColorSpace());
        result.set(color.map(|color| {
            let channel = |value: f64| (value.clamp(0.0, 1.0) * 255.0).round() as u32;
            channel(color.redComponent()) << 16
                | channel(color.greenComponent()) << 8
                | channel(color.blueComponent())
        }));
    }));
    resolved.get()
}
