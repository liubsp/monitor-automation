//! Draws the macOS app icon and writes it as an icon set, which `iconutil`
//! turns into the bundle's icon file:
//!
//! ```text
//! cargo run --example macos_icon -- AppIcon.iconset
//! ```

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    let Some(directory) = std::env::args_os().nth(1) else {
        eprintln!("usage: macos_icon <iconset directory>");
        return std::process::ExitCode::from(2);
    };
    match draw::write_iconset(std::path::Path::new(&directory)) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("the macOS icon is drawn on macOS");
}

#[cfg(target_os = "macos")]
mod draw {
    use objc2::AnyThread;
    use objc2_app_kit::{
        NSAffineTransformNSAppKitAdditions, NSBezierPath, NSBitmapImageFileType, NSBitmapImageRep,
        NSColor, NSDeviceRGBColorSpace, NSGradient, NSGraphicsContext,
    };
    use objc2_foundation::{NSAffineTransform, NSDictionary, NSPoint, NSRect, NSSize};
    use std::{fs, path::Path, ptr};

    pub fn write_iconset(directory: &Path) -> Result<(), String> {
        fs::create_dir_all(directory).map_err(|error| error.to_string())?;
        for points in [16, 32, 128, 256, 512] {
            for (scale, suffix) in [(1, ""), (2, "@2x")] {
                let name = format!("icon_{points}x{points}{suffix}.png");
                fs::write(directory.join(&name), png(points * scale)?)
                    .map_err(|error| format!("{name}: {error}"))?;
            }
        }
        Ok(())
    }

    fn png(pixels: isize) -> Result<Vec<u8>, String> {
        // SAFETY: AppKit allocates the pixels, whose format is a valid one.
        let bitmap = unsafe {
            NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
                NSBitmapImageRep::alloc(),
                ptr::null_mut(),
                pixels,
                pixels,
                8,
                4,
                true,
                false,
                NSDeviceRGBColorSpace,
                0,
                0,
            )
        }
        .ok_or("couldn't make a bitmap")?;
        let context = NSGraphicsContext::graphicsContextWithBitmapImageRep(&bitmap)
            .ok_or("couldn't draw into the bitmap")?;
        NSGraphicsContext::saveGraphicsState_class();
        NSGraphicsContext::setCurrentContext(Some(&context));
        let transform = NSAffineTransform::transform();
        transform.scaleBy(pixels as f64 / 1024.0);
        transform.concat();
        draw();
        NSGraphicsContext::restoreGraphicsState_class();
        // SAFETY: the properties are empty.
        let data = unsafe {
            bitmap.representationUsingType_properties(
                NSBitmapImageFileType::PNG,
                &NSDictionary::new(),
            )
        }
        .ok_or("couldn't encode the bitmap")?;
        Ok(data.to_vec())
    }

    /// The menu-bar icon's monitor in white on a blue tile, on a canvas of
    /// 1024 units with the margin macOS icons have.
    fn draw() {
        let color =
            |red, green, blue| NSColor::colorWithSRGBRed_green_blue_alpha(red, green, blue, 1.0);
        let tile = rounded(100.0, 100.0, 824.0, 824.0, 186.0);
        if let Some(gradient) = NSGradient::initWithStartingColor_endingColor(
            NSGradient::alloc(),
            &color(0.04, 0.33, 0.85),
            &color(0.25, 0.63, 1.0),
        ) {
            gradient.drawInBezierPath_angle(&tile, 90.0);
        }
        NSColor::whiteColor().set();
        let screen = rounded(262.0, 408.0, 500.0, 330.0, 48.0);
        screen.setLineWidth(52.0);
        screen.stroke();
        rounded(477.0, 310.0, 70.0, 90.0, 0.0).fill();
        rounded(372.0, 272.0, 280.0, 52.0, 26.0).fill();
    }

    fn rounded(
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        radius: f64,
    ) -> objc2::rc::Retained<NSBezierPath> {
        NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(
            NSRect::new(NSPoint::new(x, y), NSSize::new(width, height)),
            radius,
            radius,
        )
    }
}
