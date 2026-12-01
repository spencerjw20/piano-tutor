//! Theme colours (linear RGB, precomputed from sRGB hex).

use crate::gfx::paint::Color;

/// #F6C863
pub const GOLD_HI: Color = Color([0.92158, 0.57758, 0.12477, 1.0]);
/// #D9962A
pub const GOLD_LO: Color = Color([0.69387, 0.30499, 0.023153, 1.0]);
/// #EDE8DF
pub const TEXT: Color = Color([0.84687, 0.80695, 0.73791, 1.0]);
/// #9C9AA6
pub const TEXT_DIM: Color = Color([0.33245, 0.32314, 0.38133, 1.0]);
/// #62616C
pub const TEXT_FAINT: Color = Color([0.17, 0.168, 0.2, 1.0]);
/// #5FD69C
pub const GREEN: Color = Color([0.11444, 0.67244, 0.33245, 1.0]);
/// #FF5F6D
pub const RED: Color = Color([1.0, 0.11444, 0.15293, 1.0]);

/// Accent colours for categories.
pub fn category_color(c: piano_core::song::Category) -> Color {
    use piano_core::song::Category::*;
    match c {
        Classical => Color::hex(0xF2C35B),
        Hymn => Color::hex(0x9FB7FF),
        Holiday => Color::hex(0xFF8A7A),
        Folk => Color::hex(0x8FE0B0),
        Imported => Color::hex(0xC9A6FF),
    }
}
