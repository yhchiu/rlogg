//! Colours, font size and highlighters: everything that decides how a line is
//! painted.

use crate::settings::{Highlighter, SearchOptions, Settings, Theme};
use fltk::draw;
use fltk::enums::{Color, Font};
use rlogg_core::query::Query;

pub struct Palette {
    pub background: Color,
    pub text: Color,
    pub gutter: Color,
    pub gutter_text: Color,
    pub selection: Color,
    pub search: Color,
    pub search_text: Color,
    pub find: Color,
    pub find_text: Color,
    pub mark: Color,
    pub track: Color,
    pub thumb: Color,
    /// Background of windows and controls.
    pub panel: Color,
    /// Background of text fields.
    pub field: Color,
}

const fn rgb(hex: u32) -> Color {
    Color::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

static LIGHT: Palette = Palette {
    background: rgb(0xFFFFFF),
    text: rgb(0x1F1F1F),
    gutter: rgb(0xF4F4F4),
    gutter_text: rgb(0x767676),
    selection: rgb(0xC7DEFA),
    search: rgb(0xFFE89A),
    search_text: rgb(0x1F1F1F),
    find: rgb(0xFFB169),
    find_text: rgb(0x1F1F1F),
    mark: rgb(0x1A73D9),
    track: rgb(0xEDEDED),
    thumb: rgb(0xBDBDBD),
    panel: rgb(0xECECEC),
    field: rgb(0xFFFFFF),
};

static DARK: Palette = Palette {
    background: rgb(0x1E1E1E),
    text: rgb(0xD6D6D6),
    gutter: rgb(0x262626),
    gutter_text: rgb(0x8C8C8C),
    selection: rgb(0x2B4C73),
    search: rgb(0x6B5B1C),
    search_text: rgb(0xFFFFFF),
    find: rgb(0xA8601A),
    find_text: rgb(0xFFFFFF),
    mark: rgb(0x5AA7FF),
    track: rgb(0x2A2A2A),
    thumb: rgb(0x5A5A5A),
    panel: rgb(0x333333),
    field: rgb(0x252525),
};

pub struct CompiledHighlighter {
    pub query: Query,
    pub whole_line: bool,
    pub foreground: Option<Color>,
    pub background: Option<Color>,
}

/// Slot of FLTK's font table that holds the font for log text.
pub const LOG_FONT: Font = Font::Screen;

/// Slot with the font of menus and buttons.
pub const UI_FONT: Font = Font::Helvetica;

pub struct Look {
    pub palette: &'static Palette,
    pub font_size: i32,
    /// Font for East Asian wide characters.
    pub wide_font: Font,
    pub line_numbers: bool,
    pub hide_ansi: bool,
    pub highlighters: Vec<CompiledHighlighter>,
}

/// Parses a colour such as `#1A2B3C`.
pub fn parse_color(text: &str) -> Option<Color> {
    let hex = text.trim().strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16).ok().map(rgb)
}

pub fn compile(highlighter: &Highlighter) -> Result<CompiledHighlighter, String> {
    let options = SearchOptions {
        case_sensitive: highlighter.case_sensitive,
        regex: highlighter.regex,
        boolean: false,
        inverse: false,
    };
    let color = |text: &str| match text.trim() {
        "" => Ok(None),
        text => parse_color(text)
            .map(Some)
            .ok_or_else(|| format!("\"{text}\" is not a colour like #1A2B3C")),
    };
    Ok(CompiledHighlighter {
        query: options
            .compile(&highlighter.pattern)
            .map_err(|e| e.to_string())?,
        whole_line: highlighter.whole_line,
        foreground: color(&highlighter.foreground)?,
        background: color(&highlighter.background)?,
    })
}

impl Look {
    pub fn new(settings: &Settings) -> Self {
        Look {
            palette: match settings.theme {
                Theme::Light => &LIGHT,
                Theme::Dark => &DARK,
            },
            font_size: settings.font_size,
            wide_font: LOG_FONT,
            line_numbers: settings.line_numbers,
            hide_ansi: settings.hide_ansi,
            // The editor refuses broken rules, so only a file edited by hand
            // can contain one.
            highlighters: settings
                .highlighters
                .iter()
                .filter_map(|h| compile(h).ok())
                .collect(),
        }
    }

    /// Fonts for western languages have no East Asian characters. Other
    /// systems then take them from another font, but on Windows only a few fonts
    /// are linked to others. The font of the user interface is one of them.
    /// Needs `LOG_FONT` to be set.
    pub fn choose_wide_font(&mut self) {
        draw::set_font(LOG_FONT, self.font_size);
        // A missing character is drawn as a box that takes one cell.
        let has_wide = draw::width("\u{4E00}") > 1.5 * draw::width("0");
        self.wide_font = if has_wide { LOG_FONT } else { UI_FONT };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours() {
        assert_eq!(parse_color("#1A2b3C"), Some(rgb(0x1A2B3C)));
        for wrong in ["1A2B3C", "#1A2B3", "#GGGGGG", "", "#+12345", "red"] {
            assert_eq!(parse_color(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn broken_highlighters_are_explained() {
        let rule = |pattern: &str, foreground: &str| Highlighter {
            pattern: pattern.into(),
            foreground: foreground.into(),
            ..Default::default()
        };
        assert!(compile(&rule("a", "")).is_ok());
        assert!(compile(&rule("(", "")).is_err());
        assert!(compile(&rule("a", "red")).err().unwrap().contains("red"));
    }
}
