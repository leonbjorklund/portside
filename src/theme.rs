//! Portside's look. Lengths are DIPs (1/96 inch), colors are 0xRRGGBB as
//! `D2D1::ColorF` takes them. Values match agent-usage-overlay so the two
//! strips read as one.

pub type Rgb = u32;

pub mod font {
    pub const FAMILY: &str = "Atkinson Hyperlegible";
    pub const REGULAR: &[u8] =
        include_bytes!("../assets/fonts/atkinsonhyperlegible/AtkinsonHyperlegible-Regular.ttf");
    /// Menu branches and rows of projects that are not defaults.
    pub const ITALIC: &[u8] =
        include_bytes!("../assets/fonts/atkinsonhyperlegible/AtkinsonHyperlegible-Italic.ttf");
    /// The one weight, used by both faces (DWRITE_FONT_WEIGHT_NORMAL).
    pub const WEIGHT: u32 = 400;

    /// The count, name and port, at agent-usage-overlay's text size.
    pub const STRIP_SIZE: f32 = 13.0;
    pub const MENU_SIZE: f32 = 13.0;
    pub const DIFF_SIZE: f32 = 12.0;
    /// The strip count and menu diff counts use tabular digits.
    pub const COUNT_FEATURE: u32 = u32::from_le_bytes(*b"tnum");

    /// Ships with Windows 11; never embedded.
    pub const ICON_FAMILY: &str = "Segoe Fluent Icons";
    /// The globe fills its one-em box, which is centered in the strip.
    pub const ICON_SIZE: f32 = 12.0;
    /// The toggle view's action icons.
    pub const ACTION_SIZE: f32 = 13.0;
    pub const GLOBE: &str = "\u{E774}"; // Globe
    pub const ADD: &str = "\u{ECC8}"; // AddTo
    pub const REMOVE: &str = "\u{ECC9}"; // RemoveFrom
    pub const CLEAR: &str = "\u{E894}"; // Clear
}

pub mod color {
    use super::Rgb;

    pub const TASKBAR: Rgb = 0x1c1c1c;
    pub const TEXT: Rgb = 0xf1f3f4;
    /// Strip count and port.
    pub const TEXT_DIM: Rgb = 0x9c9c9c;
    /// Hover and pressed backgrounds are this white drawn over the background.
    pub const HOVER: Rgb = 0xffffff;
    /// White drawn over the background at this opacity.
    pub const HOVER_ALPHA: f32 = 0.08;
    pub const PRESSED_ALPHA: f32 = 0.05;
    pub const EDITOR_HOVER_ALPHA: f32 = 0.10;
    pub const EDITOR_PRESSED: Rgb = 0x000000;
    pub const EDITOR_PRESSED_ALPHA: f32 = 0.12;

    pub const MENU: Rgb = 0x2b2b2b;
    /// The menu's border and the line between its groups.
    pub const MENU_BORDER: Rgb = 0x3a3a3a;
    /// The name, branch and port of a project that isn't running.
    pub const STOPPED: Rgb = 0x949494;
    pub const DIFF_ADDED: Rgb = 0xa4cba4;
    pub const DIFF_REMOVED: Rgb = 0xd6a4a1;

    /// The globe while no servers are running.
    pub const GLOBE_EMPTY: Rgb = 0x6b6b6b;
}

/// The strip in the taskbar: the label, one hover rect holding the globe,
/// count, name and port, left to right.
pub mod strip {
    pub const HEIGHT: f32 = 26.0;
    /// Before the label's hover rect.
    pub const LEAD: f32 = 6.0;

    /// The label's hover rect, vertically centered in the strip.
    pub const HIT_H: f32 = 22.0;
    pub const HIT_RADIUS: f32 = 4.0;
    pub const LABEL_PAD_X: f32 = 6.0;

    pub const GLOBE_TO_TEXT: f32 = 7.0;
    pub const COUNT_TO_NAME: f32 = 10.0;
    /// Reserved for the name and port, so cycling never moves anything. The
    /// hover rect hugs the text, and the name is cut with "…" where it would
    /// pass this width. The port is never cut.
    pub const NAME_SLOT_W: f32 = 158.0;
    pub const NAME_TO_PORT: f32 = 5.0;
}

/// The panel above the strip: the server menu shown while the label is
/// hovered, or the toggle view opened from the right-click menu. Its bottom
/// edge touches the top of the label's hover rect, so the pointer can move
/// into it directly.
pub mod menu {
    pub const SHOW_DELAY_MS: u32 = 350;
    pub const HIDE_DELAY_MS: u32 = 500;
    pub const PAD: f32 = 5.0;
    pub const BORDER: f32 = 1.0;
    /// The 16-DIP text line with 6 DIPs above and below.
    pub const ROW_H: f32 = 28.0;
    pub const ROW_PAD_X: f32 = 8.0;
    pub const ROW_GAP: f32 = 1.0;
    pub const ROW_RADIUS: f32 = 4.0;
    /// The ribbon and its full-height button at the end of a server row.
    pub const EDITOR_ICON: f32 = 12.0;
    pub const EDITOR_W: f32 = EDITOR_ICON + 2.0 * ROW_PAD_X;
    pub const EDITOR_INSET_X: f32 = 3.0;
    pub const EDITOR_INSET_Y: f32 = 2.0;
    pub const EDITOR_RADIUS: f32 = 3.0;
    pub const FOCUS_STROKE: f32 = 1.0;
    pub const BRANCH_TO_DIFF: f32 = 9.0;
    pub const DIFF_GAP: f32 = 5.0;
    /// 44 screen pixels at 150% Windows scale, including the spinner slot.
    pub const NAME_TO_PORT_MIN: f32 = 44.0 / 1.5;

    /// The line between groups, and each bar of the drag handle.
    pub const LINE_H: f32 = 1.0;
    /// Above and below the line.
    pub const LINE_MARGIN: f32 = 2.0;
    pub const HANDLE_W: f32 = 9.0;
    pub const HANDLE_H: f32 = 7.0;
    /// The vertical center of each bar, from the top of the handle.
    pub const HANDLE_BARS: [f32; 2] = [2.0, 5.0];
    /// Left icon to name, port to action, and spinner to port.
    pub const ICON_TO_TEXT: f32 = 5.0;
    /// Fits with `ICON_TO_TEXT` inside `NAME_TO_PORT_MIN`, so nothing moves
    /// when a spinner appears.
    pub const SPINNER: f32 = 11.0;
    pub const SPINNER_RADIUS: f32 = 4.1;
    pub const SPINNER_STROKE: f32 = 1.15;
    /// Degrees of the circle drawn. The rest is the gap.
    pub const SPINNER_SWEEP: f32 = 270.0;
    pub const SPINNER_TURN_MS: u32 = 1000;
    pub const SPINNER_FRAME_MS: u32 = 33;
}
