//! Native system accent color access, as sRGB 8-bit channels.
//!
//! Each UI shell converts the tuple to its own color type; nothing here
//! depends on a UI framework. Call it on the shell's main thread.

#[cfg(target_os = "windows")]
pub fn read_system_accent() -> Option<(u8, u8, u8)> {
    use windows::UI::ViewManagement::{UIColorType, UISettings};
    let color = UISettings::new()
        .and_then(|settings| settings.GetColorValue(UIColorType::Accent))
        .ok()?;
    Some((color.R, color.G, color.B))
}

#[cfg(target_os = "macos")]
pub fn read_system_accent() -> Option<(u8, u8, u8)> {
    use objc2_app_kit::{NSColor, NSColorSpace};
    let color = NSColor::controlAccentColor();
    let color = color.colorUsingColorSpace(&NSColorSpace::sRGBColorSpace())?;
    // The components are 0..1 floats; the 8-bit rounding below is what every
    // shell did with them anyway (`rgb(0xRRGGBB)` rebuilds `u8 / 255` floats).
    fn channel(value: f32) -> u8 {
        (value.clamp(0.0, 1.0) * 255.0).round() as u8
    }
    Some((
        channel(color.redComponent()),
        channel(color.greenComponent()),
        channel(color.blueComponent()),
    ))
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub fn read_system_accent() -> Option<(u8, u8, u8)> {
    None
}
