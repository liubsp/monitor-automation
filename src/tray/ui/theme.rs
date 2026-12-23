//! The platform look of the tray windows behind one value, [`Look`]: palette,
//! type ramp, spacing, radii, sizes, and fonts. Views read every such value
//! from it, so another platform supplies its own `Look`.

use cpui::{Color, FontSet, FontSpec, Theme};

/// How the views arrange their parts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// Windows 11: cards, a marker beside the current input, and a command
    /// strip at the bottom.
    Fluent,
    /// macOS: a menu-bar panel, and grouped rows as in System Settings.
    Mac,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub layout: Layout,
    pub space: Spacing,
    pub text: TypeRamp,
    pub radius: Radii,
    pub sizes: Sizes,
    /// Interface font families, in order of preference.
    pub fonts: Vec<String>,
    pub light: Palette,
    pub dark: Palette,
}

/// Spacing steps, in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spacing {
    pub xs: f32,
    pub s: f32,
    pub m: f32,
    pub l: f32,
    pub xl: f32,
    /// Between stacked lines of text, such as a label and its description.
    pub lines: f32,
}

/// Text sizes, in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TypeRamp {
    pub caption: f32,
    pub body: f32,
    pub subtitle: f32,
    pub title: f32,
}

/// Corner radii, in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Radii {
    pub control: f32,
    pub card: f32,
}

/// Sizes of controls and windows, in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sizes {
    pub control_small: f32,
    pub control: f32,
    pub control_large: f32,
    pub row: f32,
    pub icon_small: f32,
    pub icon: f32,
    pub icon_large: f32,
    /// The current-input marker: width and height.
    pub marker: (f32, f32),
    pub key_cap: f32,
    pub key_cap_padding: f32,
    pub popup_width: f32,
    /// Between the popup and the taskbar or the screen edge.
    pub popup_margin: f32,
    pub settings_window: (f32, f32),
    pub settings_min: (f32, f32),
    /// A card's header row and its other rows in Settings.
    pub settings_header: f32,
    pub settings_row: f32,
    pub text_field: f32,
    pub capture_field: f32,
    pub action_button: f32,
}

/// The colors of one appearance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub background: Color,
    pub foreground: Color,
    /// Secondary text: descriptions and captions.
    pub text_secondary: Color,
    pub card: Color,
    pub card_stroke: Color,
    /// Hairlines between the rows of a card.
    pub divider: Color,
    pub muted: Color,
    pub muted_foreground: Color,
    pub border: Color,
    pub border_strong: Color,
    /// Standard buttons.
    pub button: Color,
    /// Text boxes and other value controls, a step above the card.
    pub control: Color,
    /// A popup or window footer, set apart from the page.
    pub footer: Color,
    pub key_cap: Color,
    pub accent: Color,
    /// Text and marks on the accent; CPUI picks black or white by contrast
    /// when there is none.
    pub accent_foreground: Option<Color>,
    /// The focus ring.
    pub ring: Color,
    pub danger: Color,
    /// The tint of an error banner, and its outline.
    pub critical_background: Color,
    pub critical_border: Color,
    pub success: Color,
    pub warning: Color,
    pub shadow: Color,
}

/// The accent color for each appearance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Accent {
    pub light: Color,
    pub dark: Color,
}

impl Accent {
    /// Windows 11's default blue.
    pub const WINDOWS_DEFAULT: Accent = Accent {
        light: Color::hex(0x005fb8),
        dark: Color::hex(0x60cdff),
    };

    /// macOS's default blue.
    pub const MACOS_DEFAULT: Accent = Accent {
        light: Color::hex(0x007aff),
        dark: Color::hex(0x0a84ff),
    };

    /// The accent from `0xRRGGBB` shades for light and dark surfaces.
    #[must_use]
    pub fn rgb(light: u32, dark: u32) -> Accent {
        Accent {
            light: Color::hex(light),
            dark: Color::hex(dark),
        }
    }
}

impl Look {
    /// Windows 11's Fluent look with the system `accent`.
    #[must_use]
    pub fn windows_11(accent: Accent) -> Look {
        Look {
            layout: Layout::Fluent,
            space: Spacing {
                xs: 4.0,
                s: 8.0,
                m: 12.0,
                l: 16.0,
                xl: 24.0,
                lines: 2.0,
            },
            text: TypeRamp {
                caption: 12.0,
                body: 14.0,
                subtitle: 20.0,
                title: 28.0,
            },
            radius: Radii {
                control: 4.0,
                card: 8.0,
            },
            sizes: Sizes {
                control_small: 24.0,
                control: 32.0,
                control_large: 40.0,
                row: 36.0,
                icon_small: 14.0,
                icon: 16.0,
                icon_large: 20.0,
                marker: (3.0, 16.0),
                key_cap: 24.0,
                key_cap_padding: 7.0,
                popup_width: 360.0,
                popup_margin: 12.0,
                settings_window: (640.0, 720.0),
                settings_min: (480.0, 400.0),
                settings_header: 68.0,
                settings_row: 60.0,
                text_field: 220.0,
                capture_field: 176.0,
                action_button: 120.0,
            },
            fonts: vec!["Segoe UI Variable Text".to_owned(), "Segoe UI".to_owned()],
            light: Palette {
                background: Color::hex(0xf3f3f3),
                foreground: Color::hex(0x1b1b1b),
                text_secondary: Color::hex(0x616161),
                card: Color::hex(0xfbfbfb),
                card_stroke: Color::hex(0xe5e5e5),
                divider: Color::hex(0xeaeaea),
                muted: Color::hex(0xebebeb),
                muted_foreground: Color::hex(0x5f5f5f),
                border: Color::hex(0xd6d6d6),
                border_strong: Color::hex(0xd1d1d1),
                button: Color::hex(0xfbfbfb),
                control: Color::hex(0xffffff),
                footer: Color::hex(0xeeeeee),
                key_cap: Color::hex(0xffffff),
                accent: accent.light,
                accent_foreground: None,
                ring: Color::hex(0x1b1b1b).alpha(0.9),
                danger: Color::hex(0xc42b1c),
                critical_background: Color::hex(0xfde7e9),
                critical_border: Color::hex(0xc42b1c).alpha(0.18),
                success: Color::hex(0x0f7b0f),
                warning: Color::hex(0x9d5d00),
                shadow: Color::hex(0x000000).alpha(0.06),
            },
            dark: Palette {
                background: Color::hex(0x202020),
                foreground: Color::hex(0xffffff),
                text_secondary: Color::hex(0xababab),
                card: Color::hex(0x2b2b2b),
                card_stroke: Color::hex(0x1d1d1d),
                divider: Color::hex(0x353535),
                muted: Color::hex(0x383838),
                muted_foreground: Color::hex(0xcfcfcf),
                border: Color::hex(0x404040),
                border_strong: Color::hex(0x3d3d3d),
                button: Color::hex(0x2d2d2d),
                control: Color::hex(0x323232),
                footer: Color::hex(0x1c1c1c),
                key_cap: Color::hex(0x373737),
                accent: accent.dark,
                accent_foreground: None,
                ring: Color::hex(0xffffff).alpha(0.9),
                danger: Color::hex(0xff99a4),
                critical_background: Color::hex(0x442726),
                critical_border: Color::hex(0xff99a4).alpha(0.18),
                success: Color::hex(0x6ccb5f),
                warning: Color::hex(0xfce100),
                shadow: Color::hex(0x000000).alpha(0.26),
            },
        }
    }

    /// The look of macOS panels and System Settings with the system `accent`.
    #[must_use]
    pub fn macos(accent: Accent) -> Look {
        Look {
            layout: Layout::Mac,
            space: Spacing {
                xs: 4.0,
                s: 8.0,
                m: 10.0,
                l: 14.0,
                xl: 20.0,
                lines: 2.0,
            },
            text: TypeRamp {
                caption: 11.0,
                body: 13.0,
                subtitle: 17.0,
                title: 22.0,
            },
            radius: Radii {
                control: 6.0,
                card: 10.0,
            },
            sizes: Sizes {
                control_small: 22.0,
                control: 28.0,
                control_large: 34.0,
                row: 30.0,
                icon_small: 13.0,
                icon: 15.0,
                icon_large: 18.0,
                marker: (3.0, 14.0),
                key_cap: 22.0,
                key_cap_padding: 6.0,
                popup_width: 320.0,
                popup_margin: 6.0,
                settings_window: (600.0, 660.0),
                settings_min: (460.0, 380.0),
                settings_header: 56.0,
                settings_row: 50.0,
                text_field: 200.0,
                capture_field: 164.0,
                action_button: 96.0,
            },
            fonts: vec!["SF Pro".to_owned(), "Helvetica Neue".to_owned()],
            light: Palette {
                background: Color::hex(0xf2f2f4),
                foreground: Color::hex(0x1d1d1f),
                text_secondary: Color::hex(0x66666b),
                card: Color::hex(0xfcfcfd),
                card_stroke: Color::hex(0xe2e2e5),
                divider: Color::hex(0xe8e8eb),
                muted: Color::hex(0xe9e9ec),
                muted_foreground: Color::hex(0x5c5c61),
                border: Color::hex(0xd4d4d8),
                border_strong: Color::hex(0xc9c9ce),
                button: Color::hex(0xffffff),
                control: Color::hex(0xffffff),
                footer: Color::hex(0xeaeaed),
                key_cap: Color::hex(0xffffff),
                accent: accent.light,
                accent_foreground: macos_on_accent(accent.light),
                ring: accent.light.alpha(0.6),
                danger: Color::hex(0xd70015),
                critical_background: Color::hex(0xfdeaea),
                critical_border: Color::hex(0xd70015).alpha(0.18),
                success: Color::hex(0x1f7a35),
                warning: Color::hex(0xa05a00),
                shadow: Color::hex(0x000000).alpha(0.06),
            },
            dark: Palette {
                background: Color::hex(0x262628),
                foreground: Color::hex(0xf5f5f7),
                text_secondary: Color::hex(0xa6a6ab),
                card: Color::hex(0x313134),
                card_stroke: Color::hex(0x3c3c40),
                divider: Color::hex(0x3e3e42),
                muted: Color::hex(0x414145),
                muted_foreground: Color::hex(0xc9c9ce),
                border: Color::hex(0x4a4a4f),
                border_strong: Color::hex(0x57575c),
                button: Color::hex(0x3d3d41),
                control: Color::hex(0x29292b),
                footer: Color::hex(0x212123),
                key_cap: Color::hex(0x404044),
                accent: accent.dark,
                accent_foreground: macos_on_accent(accent.dark),
                ring: accent.dark.alpha(0.6),
                danger: Color::hex(0xff6961),
                critical_background: Color::hex(0x472a2b),
                critical_border: Color::hex(0xff6961).alpha(0.18),
                success: Color::hex(0x5fd37a),
                warning: Color::hex(0xffb340),
                shadow: Color::hex(0x000000).alpha(0.26),
            },
        }
    }

    /// CPUI's light and dark themes for this look.
    #[must_use]
    pub fn themes(&self) -> (Theme, Theme) {
        (
            self.theme(&self.light, Theme::light()),
            self.theme(&self.dark, Theme::dark()),
        )
    }

    fn theme(&self, palette: &Palette, base: Theme) -> Theme {
        let theme = Theme {
            background: palette.background,
            foreground: palette.foreground,
            surface: palette.card,
            muted: palette.muted,
            muted_foreground: palette.muted_foreground,
            border: palette.border,
            border_strong: palette.border_strong,
            secondary: palette.button,
            secondary_foreground: palette.foreground,
            danger: palette.danger,
            success: palette.success,
            warning: palette.warning,
            shadow: palette.shadow,
            ..base
        }
        .with_accent(palette.accent);
        Theme {
            accent_foreground: palette.accent_foreground.unwrap_or(theme.accent_foreground),
            ring: palette.ring,
            font_size: self.text.body,
            font_size_sm: self.text.caption,
            font_size_heading: self.text.subtitle,
            font_size_title: self.text.title,
            radius_sm: self.radius.control,
            radius: self.radius.control,
            radius_lg: self.radius.card,
            control_height_sm: self.sizes.control_small,
            control_height: self.sizes.control,
            control_height_lg: self.sizes.control_large,
            row_height: self.sizes.row,
            spacing: self.space.s,
            ..theme
        }
    }

    /// The fonts for this look.
    #[must_use]
    pub fn font_set(&self) -> FontSet {
        let mut fonts = FontSet::default();
        fonts.ui = self
            .fonts
            .iter()
            .map(|name| FontSpec::Name(name.clone()))
            .collect();
        fonts
    }

    /// `height`, made around a line of `text`-sized text, grown by as much
    /// as that text grows at `theme`'s text scale. CPUI grows text sizes and
    /// its own control heights with the Windows text size, but not fixed
    /// heights.
    #[must_use]
    pub fn around_text(theme: &Theme, height: f32, text: f32) -> f32 {
        height + (theme.text_size(text) - text).max(0.0)
    }

    /// The palette of the appearance `theme` is in.
    #[must_use]
    pub fn palette(&self, theme: &Theme) -> &Palette {
        if theme.is_dark() {
            &self.dark
        } else {
            &self.light
        }
    }
}

/// White on every accent but the bright ones, such as yellow, as macOS draws
/// its buttons, where contrast alone would pick black on the default blue.
fn macos_on_accent(accent: Color) -> Option<Color> {
    let brightness = 0.299 * accent.r + 0.587 * accent.g + 0.114 * accent.b;
    (brightness < 0.75).then_some(Color::hex(0xffffff))
}
