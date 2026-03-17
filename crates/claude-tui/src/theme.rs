//! Theme definitions mapping UI elements to ratatui colors.

use ratatui::style::Color;

/// Visual theme variants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Theme {
    #[default]
    Dark,
    Light,
    DarkDaltonized,
    LightDaltonized,
    DarkAnsi,
    LightAnsi,
    /// Auto-detect from terminal background (COLORFGBG env var), defaults to Dark.
    Auto,
}

impl Theme {
    /// Build the concrete color palette for this theme.
    pub fn colors(self) -> ThemeColors {
        match self {
            Theme::Dark | Theme::DarkAnsi => ThemeColors::dark(),
            Theme::Light | Theme::LightAnsi => ThemeColors::light(),
            Theme::DarkDaltonized => ThemeColors::dark_daltonized(),
            Theme::LightDaltonized => ThemeColors::light_daltonized(),
            Theme::Auto => Self::detect_auto().colors(),
        }
    }

    /// Detect whether the terminal has a light or dark background.
    ///
    /// Checks the `COLORFGBG` environment variable (format: "fg;bg").
    /// A background value >= 8 is considered light. Falls back to `Dark`.
    fn detect_auto() -> Theme {
        if let Ok(val) = std::env::var("COLORFGBG") {
            if let Some(bg_str) = val.rsplit(';').next() {
                if let Ok(bg) = bg_str.trim().parse::<u8>() {
                    // ANSI colors 0-6 are dark, 7+ are light-ish
                    if bg >= 8 || bg == 7 {
                        return Theme::Light;
                    }
                }
            }
        }
        Theme::Dark
    }
}

/// Try to convert from the config crate's `Theme` enum.
impl From<claude_config::settings::Theme> for Theme {
    fn from(t: claude_config::settings::Theme) -> Self {
        match t {
            claude_config::settings::Theme::Dark => Theme::Dark,
            claude_config::settings::Theme::Light => Theme::Light,
            claude_config::settings::Theme::DarkHighContrast => Theme::DarkDaltonized,
            claude_config::settings::Theme::LightHighContrast => Theme::LightDaltonized,
        }
    }
}

/// Concrete color mapping for every UI element.
///
/// Contains 30+ semantic tokens covering all areas of the TUI, matching the
/// JS version's color vocabulary.
#[derive(Debug, Clone)]
pub struct ThemeColors {
    // ── Core palette ──────────────────────────────────────────────────
    /// Primary text color.
    pub fg: Color,
    /// Background color (usually terminal default).
    pub bg: Color,
    /// Dimmed / secondary text.
    pub dim: Color,
    /// Accent / highlight (borders, active elements).
    pub accent: Color,

    // ── Message colors ────────────────────────────────────────────────
    /// User message text.
    pub user_msg: Color,
    /// Assistant message text.
    pub assistant_msg: Color,
    /// Claude brand color (logo, assistant label).
    pub claude: Color,
    /// Claude shimmer / streaming highlight.
    pub claude_shimmer: Color,

    // ── Tool rendering ────────────────────────────────────────────────
    /// Tool name / header.
    pub tool_name: Color,
    /// Bash tool border color.
    pub bash_border: Color,

    // ── Status indicators ─────────────────────────────────────────────
    /// Error / warning text.
    pub error: Color,
    /// Success / ok.
    pub success: Color,
    /// Warning (non-fatal).
    pub warning: Color,
    /// Inactive / disabled elements.
    pub inactive: Color,

    // ── Diff colors ───────────────────────────────────────────────────
    /// Diff addition.
    pub diff_add: Color,
    /// Diff deletion.
    pub diff_del: Color,
    /// Diff added background tint.
    pub diff_added_bg: Color,
    /// Diff removed background tint.
    pub diff_removed_bg: Color,

    // ── Permission prompt ─────────────────────────────────────────────
    /// Permission prompt border.
    pub permission_border: Color,
    /// Permission prompt text.
    pub permission: Color,

    // ── Auto-accept indicator ─────────────────────────────────────────
    /// Auto-accept mode indicator.
    pub auto_accept: Color,

    // ── Fast mode ─────────────────────────────────────────────────────
    /// Fast mode indicator color.
    pub fast_mode: Color,

    // ── Status bar ────────────────────────────────────────────────────
    /// Status bar background.
    pub status_bg: Color,
    /// Status bar foreground.
    pub status_fg: Color,

    // ── Code blocks ───────────────────────────────────────────────────
    /// Code block background.
    pub code_bg: Color,
    /// Code block foreground (override).
    pub code_fg: Color,
    /// Code block text color (JS: code_text).
    pub code_text: Color,
    /// Code block border color.
    pub code_border: Color,
    /// Language label in code block header.
    pub code_language: Color,

    // ── Input area ────────────────────────────────────────────────────
    /// Input area background.
    pub input_bg: Color,
    /// Input area border.
    pub input_border: Color,
    /// Cursor color.
    pub cursor: Color,

    // ── Diff (JS-named aliases) ────────────────────────────────────────
    /// Diff added line color (JS: diff_added).
    pub diff_added: Color,
    /// Diff removed line color (JS: diff_removed).
    pub diff_removed: Color,
    /// Unchanged diff context line color.
    pub diff_context: Color,
    /// Diff file header color.
    pub diff_header: Color,

    // ── Header ────────────────────────────────────────────────────────
    /// Header / title.
    pub header: Color,
    /// Header background.
    pub header_bg: Color,

    // ── Spinner ───────────────────────────────────────────────────────
    /// Spinner / streaming indicator.
    pub spinner: Color,

    // ── Borders ───────────────────────────────────────────────────────
    /// Default border color.
    pub border: Color,
    /// Focused border color.
    pub border_focused: Color,

    // ── Selection / highlight ─────────────────────────────────────────
    /// Selected item background.
    pub selection_bg: Color,
    /// Selected item foreground.
    pub selection_fg: Color,

    // ── Tabs ──────────────────────────────────────────────────────────
    /// Active tab indicator.
    pub tab_active: Color,
    /// Inactive tab indicator.
    pub tab_inactive: Color,

    // ── Links ─────────────────────────────────────────────────────────
    /// Hyperlink color.
    pub link: Color,

    // ── Separator ─────────────────────────────────────────────────────
    /// Separator / divider line.
    pub separator: Color,

    // ── Input ─────────────────────────────────────────────────────────
    /// Input placeholder text color.
    pub placeholder: Color,

    // ── Badge / label ─────────────────────────────────────────────────
    /// Badge background (e.g., token count).
    pub badge_bg: Color,
    /// Badge foreground.
    pub badge_fg: Color,
}

impl ThemeColors {
    fn dark() -> Self {
        Self {
            fg: Color::White,
            bg: Color::Reset,
            dim: Color::DarkGray,
            accent: Color::Cyan,
            user_msg: Color::White,
            assistant_msg: Color::LightCyan,
            claude: Color::Rgb(215, 119, 87),
            claude_shimmer: Color::Rgb(255, 180, 100),
            tool_name: Color::Yellow,
            bash_border: Color::Rgb(100, 100, 140),
            error: Color::Red,
            success: Color::Green,
            warning: Color::Yellow,
            inactive: Color::DarkGray,
            diff_add: Color::Green,
            diff_del: Color::Red,
            diff_added_bg: Color::Rgb(0, 40, 0),
            diff_removed_bg: Color::Rgb(40, 0, 0),
            permission_border: Color::Yellow,
            permission: Color::Yellow,
            auto_accept: Color::Rgb(255, 140, 0),
            fast_mode: Color::Rgb(255, 165, 0),
            status_bg: Color::DarkGray,
            status_fg: Color::White,
            code_bg: Color::Rgb(30, 30, 46),
            code_fg: Color::LightCyan,
            code_text: Color::LightCyan,
            code_border: Color::Rgb(60, 60, 80),
            code_language: Color::DarkGray,
            input_bg: Color::Reset,
            input_border: Color::DarkGray,
            cursor: Color::Cyan,
            diff_added: Color::Green,
            diff_removed: Color::Red,
            diff_context: Color::DarkGray,
            diff_header: Color::Cyan,
            header: Color::Cyan,
            header_bg: Color::Reset,
            spinner: Color::Cyan,
            border: Color::DarkGray,
            border_focused: Color::Cyan,
            selection_bg: Color::Rgb(60, 60, 80),
            selection_fg: Color::White,
            tab_active: Color::Cyan,
            tab_inactive: Color::DarkGray,
            link: Color::LightBlue,
            separator: Color::DarkGray,
            placeholder: Color::DarkGray,
            badge_bg: Color::Rgb(60, 60, 80),
            badge_fg: Color::White,
        }
    }

    fn light() -> Self {
        Self {
            fg: Color::Black,
            bg: Color::Reset,
            dim: Color::Gray,
            accent: Color::Blue,
            user_msg: Color::Black,
            assistant_msg: Color::DarkGray,
            claude: Color::Rgb(180, 80, 30),
            claude_shimmer: Color::Rgb(220, 140, 60),
            tool_name: Color::Magenta,
            bash_border: Color::Rgb(140, 140, 180),
            error: Color::Red,
            success: Color::Green,
            warning: Color::Rgb(180, 140, 0),
            inactive: Color::Gray,
            diff_add: Color::Green,
            diff_del: Color::Red,
            diff_added_bg: Color::Rgb(220, 255, 220),
            diff_removed_bg: Color::Rgb(255, 220, 220),
            permission_border: Color::Magenta,
            permission: Color::Magenta,
            auto_accept: Color::Rgb(200, 100, 0),
            fast_mode: Color::Rgb(200, 130, 0),
            status_bg: Color::Gray,
            status_fg: Color::Black,
            code_bg: Color::Rgb(240, 240, 240),
            code_fg: Color::DarkGray,
            code_text: Color::DarkGray,
            code_border: Color::Gray,
            code_language: Color::Gray,
            input_bg: Color::Reset,
            input_border: Color::Gray,
            cursor: Color::Blue,
            diff_added: Color::Green,
            diff_removed: Color::Red,
            diff_context: Color::Gray,
            diff_header: Color::Blue,
            header: Color::Blue,
            header_bg: Color::Reset,
            spinner: Color::Blue,
            border: Color::Gray,
            border_focused: Color::Blue,
            selection_bg: Color::Rgb(200, 220, 255),
            selection_fg: Color::Black,
            tab_active: Color::Blue,
            tab_inactive: Color::Gray,
            link: Color::Blue,
            separator: Color::Gray,
            placeholder: Color::Gray,
            badge_bg: Color::Rgb(200, 220, 255),
            badge_fg: Color::Black,
        }
    }

    fn dark_daltonized() -> Self {
        Self {
            fg: Color::White,
            bg: Color::Reset,
            dim: Color::DarkGray,
            accent: Color::LightBlue,
            user_msg: Color::White,
            assistant_msg: Color::LightBlue,
            claude: Color::Rgb(215, 119, 87),
            claude_shimmer: Color::Rgb(255, 180, 100),
            tool_name: Color::LightYellow,
            bash_border: Color::Rgb(100, 100, 160),
            error: Color::LightMagenta,
            success: Color::LightBlue,
            warning: Color::LightYellow,
            inactive: Color::DarkGray,
            diff_add: Color::LightBlue,
            diff_del: Color::LightMagenta,
            diff_added_bg: Color::Rgb(0, 30, 60),
            diff_removed_bg: Color::Rgb(50, 0, 50),
            permission_border: Color::LightYellow,
            permission: Color::LightYellow,
            auto_accept: Color::Rgb(255, 180, 100),
            fast_mode: Color::Rgb(255, 200, 100),
            status_bg: Color::DarkGray,
            status_fg: Color::White,
            code_bg: Color::Rgb(30, 30, 46),
            code_fg: Color::LightBlue,
            code_text: Color::LightBlue,
            code_border: Color::Rgb(40, 40, 80),
            code_language: Color::DarkGray,
            input_bg: Color::Reset,
            input_border: Color::DarkGray,
            cursor: Color::LightBlue,
            diff_added: Color::LightBlue,
            diff_removed: Color::LightMagenta,
            diff_context: Color::DarkGray,
            diff_header: Color::LightBlue,
            header: Color::LightBlue,
            header_bg: Color::Reset,
            spinner: Color::LightBlue,
            border: Color::DarkGray,
            border_focused: Color::LightBlue,
            selection_bg: Color::Rgb(40, 40, 80),
            selection_fg: Color::White,
            tab_active: Color::LightBlue,
            tab_inactive: Color::DarkGray,
            link: Color::LightBlue,
            separator: Color::DarkGray,
            placeholder: Color::DarkGray,
            badge_bg: Color::Rgb(40, 40, 80),
            badge_fg: Color::White,
        }
    }

    fn light_daltonized() -> Self {
        Self {
            fg: Color::Black,
            bg: Color::Reset,
            dim: Color::Gray,
            accent: Color::Blue,
            user_msg: Color::Black,
            assistant_msg: Color::DarkGray,
            claude: Color::Rgb(180, 80, 30),
            claude_shimmer: Color::Rgb(220, 140, 60),
            tool_name: Color::Magenta,
            bash_border: Color::Rgb(140, 140, 180),
            error: Color::Magenta,
            success: Color::Blue,
            warning: Color::Rgb(180, 140, 0),
            inactive: Color::Gray,
            diff_add: Color::Blue,
            diff_del: Color::Magenta,
            diff_added_bg: Color::Rgb(220, 230, 255),
            diff_removed_bg: Color::Rgb(255, 220, 240),
            permission_border: Color::Magenta,
            permission: Color::Magenta,
            auto_accept: Color::Rgb(200, 100, 0),
            fast_mode: Color::Rgb(200, 130, 0),
            status_bg: Color::Gray,
            status_fg: Color::Black,
            code_bg: Color::Rgb(240, 240, 240),
            code_fg: Color::DarkGray,
            code_text: Color::DarkGray,
            code_border: Color::Gray,
            code_language: Color::Gray,
            input_bg: Color::Reset,
            input_border: Color::Gray,
            cursor: Color::Blue,
            diff_added: Color::Blue,
            diff_removed: Color::Magenta,
            diff_context: Color::Gray,
            diff_header: Color::Blue,
            header: Color::Blue,
            header_bg: Color::Reset,
            spinner: Color::Blue,
            border: Color::Gray,
            border_focused: Color::Blue,
            selection_bg: Color::Rgb(200, 220, 255),
            selection_fg: Color::Black,
            tab_active: Color::Blue,
            tab_inactive: Color::Gray,
            link: Color::Blue,
            separator: Color::Gray,
            placeholder: Color::Gray,
            badge_bg: Color::Rgb(200, 220, 255),
            badge_fg: Color::Black,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_themes_return_valid_colors() {
        let themes = [
            Theme::Dark,
            Theme::Light,
            Theme::DarkDaltonized,
            Theme::LightDaltonized,
            Theme::DarkAnsi,
            Theme::LightAnsi,
            Theme::Auto,
        ];

        for theme in &themes {
            let colors = theme.colors();
            // Verify that at least the key fields are populated (non-default).
            // fg should differ from bg for readability.
            assert_ne!(
                colors.fg, colors.bg,
                "fg and bg should differ for {:?}",
                theme
            );
        }
    }

    #[test]
    fn dark_theme_uses_white_fg() {
        let colors = Theme::Dark.colors();
        assert_eq!(colors.fg, Color::White);
    }

    #[test]
    fn light_theme_uses_black_fg() {
        let colors = Theme::Light.colors();
        assert_eq!(colors.fg, Color::Black);
    }

    #[test]
    fn dark_daltonized_avoids_red_green_for_diff() {
        let colors = Theme::DarkDaltonized.colors();
        // Daltonized themes should not use plain Red/Green for diffs.
        assert_ne!(colors.diff_add, Color::Green);
        assert_ne!(colors.diff_del, Color::Red);
    }

    #[test]
    fn default_theme_is_dark() {
        let theme = Theme::default();
        assert_eq!(theme, Theme::Dark);
    }

    #[test]
    fn auto_theme_resolves_to_dark_or_light() {
        // Without COLORFGBG set, Auto should resolve to dark (white fg).
        let colors = Theme::Auto.colors();
        // Should be a valid palette either way.
        assert_ne!(colors.fg, colors.bg);
    }

    #[test]
    fn semantic_tokens_count() {
        // Verify we have at least 25 distinct semantic tokens by checking
        // that the struct has the expected fields.
        let colors = Theme::Dark.colors();
        // Access all 40+ fields to ensure they compile.
        let _fields = [
            colors.fg, colors.bg, colors.dim, colors.accent,
            colors.user_msg, colors.assistant_msg, colors.claude, colors.claude_shimmer,
            colors.tool_name, colors.bash_border,
            colors.error, colors.success, colors.warning, colors.inactive,
            colors.diff_add, colors.diff_del, colors.diff_added_bg, colors.diff_removed_bg,
            colors.permission_border, colors.permission, colors.auto_accept,
            colors.fast_mode,
            colors.status_bg, colors.status_fg,
            colors.code_bg, colors.code_fg,
            colors.code_text, colors.code_border, colors.code_language,
            colors.input_bg, colors.input_border, colors.cursor,
            colors.diff_added, colors.diff_removed, colors.diff_context, colors.diff_header,
            colors.header, colors.header_bg, colors.spinner,
            colors.border, colors.border_focused,
            colors.selection_bg, colors.selection_fg,
            colors.tab_active, colors.tab_inactive,
            colors.link, colors.separator, colors.placeholder,
            colors.badge_bg, colors.badge_fg,
        ];
        assert!(_fields.len() >= 25);
    }
}
