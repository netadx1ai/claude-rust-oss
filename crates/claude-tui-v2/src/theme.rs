//! Theme definitions mapping UI elements to ratatui colors.
//!
//! Color values match the JS Claude Code TUI exactly (from `cli.js` module 20-tui.js).
//! Reference: `docs/claude-code/17-tui-js-complete.md` Section 4.

use crate::core::view::CellColor;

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
            Theme::Dark => ThemeColors::dark(),
            Theme::Light => ThemeColors::light(),
            Theme::DarkDaltonized => ThemeColors::dark_daltonized(),
            Theme::LightDaltonized => ThemeColors::light_daltonized(),
            Theme::DarkAnsi => ThemeColors::dark_ansi(),
            Theme::LightAnsi => ThemeColors::light_ansi(),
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
            claude_config::settings::Theme::DarkAnsi => Theme::DarkAnsi,
            claude_config::settings::Theme::LightAnsi => Theme::LightAnsi,
            claude_config::settings::Theme::Auto => Theme::Auto,
        }
    }
}

/// Convert back to the config crate's `Theme` enum for persistence.
impl From<Theme> for claude_config::settings::Theme {
    fn from(t: Theme) -> Self {
        match t {
            Theme::Dark => claude_config::settings::Theme::Dark,
            Theme::Light => claude_config::settings::Theme::Light,
            Theme::DarkDaltonized => claude_config::settings::Theme::DarkHighContrast,
            Theme::LightDaltonized => claude_config::settings::Theme::LightHighContrast,
            Theme::DarkAnsi => claude_config::settings::Theme::DarkAnsi,
            Theme::LightAnsi => claude_config::settings::Theme::LightAnsi,
            Theme::Auto => claude_config::settings::Theme::Auto,
        }
    }
}

/// Concrete color mapping for every UI element.
///
/// Contains 80+ semantic tokens covering all areas of the TUI, matching the
/// JS version's color vocabulary exactly.
#[derive(Debug, Clone)]
pub struct ThemeColors {
    /// Whether this is a dark theme (affects syntax highlighting theme choice).
    pub is_dark: bool,
    /// Optional user override for the syntect syntax highlighting theme name.
    pub syntax_theme_override: Option<String>,

    // ── Core palette ──────────────────────────────────────────────────
    /// Primary text color (JS: `text`).
    pub fg: CellColor,
    /// Background color (usually terminal default).
    pub bg: CellColor,
    /// Dimmed / secondary text (JS: `inactive`).
    pub dim: CellColor,
    /// Accent / highlight (borders, active elements) (JS: `background`).
    pub accent: CellColor,
    /// Text on colored backgrounds (JS: `inverseText`).
    pub inverse_text: CellColor,
    /// Very dim decorative text (JS: `subtle`).
    pub subtle: CellColor,

    // ── Message colors ────────────────────────────────────────────────
    /// User message text.
    pub user_msg: CellColor,
    /// Assistant message text.
    pub assistant_msg: CellColor,
    /// Claude brand color (JS: `claude`).
    pub claude: CellColor,
    /// Claude shimmer / streaming highlight (JS: `claudeShimmer`).
    pub claude_shimmer: CellColor,
    /// System spinner blue (JS: `claudeBlue_FOR_SYSTEM_SPINNER`).
    pub claude_blue: CellColor,
    /// System spinner shimmer (JS: `claudeBlueShimmer_FOR_SYSTEM_SPINNER`).
    pub claude_blue_shimmer: CellColor,

    // ── Tool rendering ────────────────────────────────────────────────
    /// Tool name / header.
    pub tool_name: CellColor,
    /// Bash tool border color (JS: `bashBorder`).
    pub bash_border: CellColor,

    // ── Status indicators ─────────────────────────────────────────────
    /// Error text (JS: `error`).
    pub error: CellColor,
    /// Success text (JS: `success`).
    pub success: CellColor,
    /// Warning text (JS: `warning`).
    pub warning: CellColor,
    /// Warning shimmer (JS: `warningShimmer`).
    pub warning_shimmer: CellColor,
    /// Inactive / disabled elements (JS: `inactive`).
    pub inactive: CellColor,
    /// Inactive shimmer (JS: `inactiveShimmer`).
    pub inactive_shimmer: CellColor,

    // ── Diff colors ───────────────────────────────────────────────────
    /// Diff addition background (JS: `diffAdded`).
    pub diff_add: CellColor,
    /// Diff deletion background (JS: `diffRemoved`).
    pub diff_del: CellColor,
    /// Diff added background tint (alias).
    pub diff_added_bg: CellColor,
    /// Diff removed background tint (alias).
    pub diff_removed_bg: CellColor,
    /// Diff added dimmed context (JS: `diffAddedDimmed`).
    pub diff_added_dimmed: CellColor,
    /// Diff removed dimmed context (JS: `diffRemovedDimmed`).
    pub diff_removed_dimmed: CellColor,
    /// Diff added word highlight (JS: `diffAddedWord`).
    pub diff_added_word: CellColor,
    /// Diff removed word highlight (JS: `diffRemovedWord`).
    pub diff_removed_word: CellColor,

    // ── Permission prompt ─────────────────────────────────────────────
    /// Permission prompt border (JS: `permission`).
    pub permission_border: CellColor,
    /// Permission prompt text (JS: `permission`).
    pub permission: CellColor,
    /// Permission shimmer (JS: `permissionShimmer`).
    pub permission_shimmer: CellColor,

    // ── Mode indicators ─────────────────────────────────────────────
    /// Auto-accept mode indicator (JS: `autoAccept`).
    pub auto_accept: CellColor,
    /// Fast mode indicator color (JS: `fastMode`).
    pub fast_mode: CellColor,
    /// Fast mode shimmer (JS: `fastModeShimmer`).
    pub fast_mode_shimmer: CellColor,
    /// Plan mode accent (JS: `planMode`).
    pub plan_mode: CellColor,
    /// IDE integration color (JS: `ide`).
    pub ide: CellColor,

    // ── Status bar ────────────────────────────────────────────────────
    /// Status bar background.
    pub status_bg: CellColor,
    /// Status bar foreground.
    pub status_fg: CellColor,

    // ── Code blocks ───────────────────────────────────────────────────
    /// Code block background.
    pub code_bg: CellColor,
    /// Code block foreground (override).
    pub code_fg: CellColor,
    /// Code block text color (JS: code_text).
    pub code_text: CellColor,
    /// Code block border color.
    pub code_border: CellColor,
    /// Language label in code block header.
    pub code_language: CellColor,

    // ── Input area ────────────────────────────────────────────────────
    /// Input area background.
    pub input_bg: CellColor,
    /// Input area border (JS: `promptBorder`).
    pub input_border: CellColor,
    /// Input border shimmer (JS: `promptBorderShimmer`).
    pub input_border_shimmer: CellColor,
    /// Cursor color.
    pub cursor: CellColor,

    // ── Diff (JS-named aliases) ────────────────────────────────────────
    /// Diff added line color (JS: diffAdded).
    pub diff_added: CellColor,
    /// Diff removed line color (JS: diffRemoved).
    pub diff_removed: CellColor,
    /// Unchanged diff context line color.
    pub diff_context: CellColor,
    /// Diff file header color.
    pub diff_header: CellColor,

    // ── Header ────────────────────────────────────────────────────────
    /// Header / title.
    pub header: CellColor,
    /// Header background.
    pub header_bg: CellColor,

    // ── Spinner ───────────────────────────────────────────────────────
    /// Spinner / streaming indicator.
    pub spinner: CellColor,

    // ── Borders ───────────────────────────────────────────────────────
    /// Default border color.
    pub border: CellColor,
    /// Focused border color.
    pub border_focused: CellColor,

    // ── Selection / highlight ─────────────────────────────────────────
    /// Selected item background (JS: `selectionBackground`).
    pub selection_bg: CellColor,
    /// Selected item foreground.
    pub selection_fg: CellColor,

    // ── Tabs ──────────────────────────────────────────────────────────
    /// Active tab indicator.
    pub tab_active: CellColor,
    /// Inactive tab indicator.
    pub tab_inactive: CellColor,

    // ── Links ─────────────────────────────────────────────────────────
    /// Hyperlink color.
    pub link: CellColor,

    // ── Separator ─────────────────────────────────────────────────────
    /// Separator / divider line.
    pub separator: CellColor,

    // ── Input ─────────────────────────────────────────────────────────
    /// Input placeholder text color.
    pub placeholder: CellColor,
    /// Suggestion text color (JS: `suggestion`).
    pub suggestion: CellColor,
    /// Memory/remember feature color (JS: `remember`).
    pub remember: CellColor,

    // ── Badge / label ─────────────────────────────────────────────────
    /// Badge background (e.g., token count).
    pub badge_bg: CellColor,
    /// Badge foreground.
    pub badge_fg: CellColor,

    // ── Merged / PR status ────────────────────────────────────────────
    /// Merged status color (JS: `merged`).
    pub merged: CellColor,

    // ── Brief mode labels ─────────────────────────────────────────────
    /// Brief mode "You" label (JS: `briefLabelYou`).
    pub brief_label_you: CellColor,
    /// Brief mode "Claude" label (JS: `briefLabelClaude`).
    pub brief_label_claude: CellColor,

    // ── Professional / integration ────────────────────────────────────
    /// Professional features color (JS: `professionalBlue`).
    pub professional_blue: CellColor,
    /// Chrome integration color (JS: `chromeYellow`).
    pub chrome_yellow: CellColor,

    // ── Message backgrounds ───────────────────────────────────────────
    /// User message background (JS: `userMessageBackground`).
    pub user_message_bg: CellColor,
    /// Bash tool message background (JS: `bashMessageBackgroundColor`).
    pub bash_message_bg: CellColor,
    /// Memory feature background (JS: `memoryBackgroundColor`).
    pub memory_bg: CellColor,

    // ── Rate limit ────────────────────────────────────────────────────
    /// Rate limit bar fill (JS: `rate_limit_fill`).
    pub rate_limit_fill: CellColor,
    /// Rate limit bar empty (JS: `rate_limit_empty`).
    pub rate_limit_empty: CellColor,

    // ── Sub-agent palette (8 colors) ──────────────────────────────────
    pub subagent_colors: [CellColor; 8],

    // ── Rainbow shimmer (7 base + 7 shimmer) ──────────────────────────
    pub rainbow: [CellColor; 7],
    pub rainbow_shimmer: [CellColor; 7],
}

impl ThemeColors {
    // ── Dark Theme — JS exact values from `Kd5` ──────────────────────
    fn dark() -> Self {
        Self {
            is_dark: true,
            syntax_theme_override: None,
            // Core
            fg: CellColor::Rgb(255, 255, 255),        // text
            bg: CellColor::Reset,
            dim: CellColor::Rgb(153, 153, 153),        // inactive
            accent: CellColor::Rgb(0, 204, 204),       // background (cyan accent)
            inverse_text: CellColor::Rgb(0, 0, 0),
            subtle: CellColor::Rgb(80, 80, 80),

            // Messages
            user_msg: CellColor::Rgb(255, 255, 255),
            assistant_msg: CellColor::Rgb(255, 255, 255),
            claude: CellColor::Rgb(215, 119, 87),
            claude_shimmer: CellColor::Rgb(235, 159, 127),
            claude_blue: CellColor::Rgb(147, 165, 255),
            claude_blue_shimmer: CellColor::Rgb(177, 195, 255),

            // Tools
            tool_name: CellColor::Rgb(215, 119, 87),  // match claude color
            bash_border: CellColor::Rgb(253, 93, 177), // hot pink

            // Status
            error: CellColor::Rgb(255, 107, 128),      // salmon red
            success: CellColor::Rgb(78, 186, 101),      // green
            warning: CellColor::Rgb(255, 193, 7),       // gold
            warning_shimmer: CellColor::Rgb(255, 223, 57),
            inactive: CellColor::Rgb(153, 153, 153),
            inactive_shimmer: CellColor::Rgb(193, 193, 193),

            // Diff
            diff_add: CellColor::Rgb(34, 92, 43),
            diff_del: CellColor::Rgb(122, 41, 54),
            diff_added_bg: CellColor::Rgb(34, 92, 43),
            diff_removed_bg: CellColor::Rgb(122, 41, 54),
            diff_added_dimmed: CellColor::Rgb(71, 88, 74),
            diff_removed_dimmed: CellColor::Rgb(105, 72, 77),
            diff_added_word: CellColor::Rgb(56, 166, 96),
            diff_removed_word: CellColor::Rgb(179, 89, 107),

            // Permission
            permission_border: CellColor::Rgb(177, 185, 249),
            permission: CellColor::Rgb(177, 185, 249),     // periwinkle
            permission_shimmer: CellColor::Rgb(207, 215, 255),

            // Mode indicators
            auto_accept: CellColor::Rgb(175, 135, 255),     // purple
            fast_mode: CellColor::Rgb(255, 120, 20),         // orange
            fast_mode_shimmer: CellColor::Rgb(255, 165, 70),
            plan_mode: CellColor::Rgb(72, 150, 140),         // teal
            ide: CellColor::Rgb(71, 130, 200),

            // Status bar
            status_bg: CellColor::Rgb(80, 80, 80),
            status_fg: CellColor::Rgb(255, 255, 255),

            // Code blocks
            code_bg: CellColor::Rgb(30, 30, 46),
            code_fg: CellColor::Rgb(255, 255, 255),
            code_text: CellColor::Rgb(255, 255, 255),
            code_border: CellColor::Rgb(80, 80, 80),
            code_language: CellColor::Rgb(153, 153, 153),

            // Input
            input_bg: CellColor::Reset,
            input_border: CellColor::Rgb(136, 136, 136),      // promptBorder
            input_border_shimmer: CellColor::Rgb(166, 166, 166),
            cursor: CellColor::Rgb(0, 204, 204),

            // Diff aliases
            diff_added: CellColor::Rgb(34, 92, 43),
            diff_removed: CellColor::Rgb(122, 41, 54),
            diff_context: CellColor::Rgb(153, 153, 153),
            diff_header: CellColor::Rgb(0, 204, 204),

            // Header
            header: CellColor::Rgb(215, 119, 87),   // claude color for header
            header_bg: CellColor::Reset,

            // Spinner
            spinner: CellColor::Rgb(215, 119, 87),

            // Borders
            border: CellColor::Rgb(80, 80, 80),
            border_focused: CellColor::Rgb(0, 204, 204),

            // Selection
            selection_bg: CellColor::Rgb(38, 58, 94),
            selection_fg: CellColor::Rgb(255, 255, 255),

            // Tabs
            tab_active: CellColor::Rgb(0, 204, 204),
            tab_inactive: CellColor::Rgb(153, 153, 153),

            // Links
            link: CellColor::Rgb(147, 165, 255),

            // Separator
            separator: CellColor::Rgb(80, 80, 80),

            // Input extras
            placeholder: CellColor::Rgb(153, 153, 153),
            suggestion: CellColor::Rgb(177, 185, 249),
            remember: CellColor::Rgb(177, 185, 249),

            // Badge
            badge_bg: CellColor::Rgb(38, 58, 94),
            badge_fg: CellColor::Rgb(255, 255, 255),

            // Merged
            merged: CellColor::Rgb(175, 135, 255),

            // Brief labels
            brief_label_you: CellColor::Rgb(122, 180, 232),
            brief_label_claude: CellColor::Rgb(215, 119, 87),

            // Professional
            professional_blue: CellColor::Rgb(106, 155, 204),
            chrome_yellow: CellColor::Rgb(251, 188, 4),

            // Message backgrounds
            user_message_bg: CellColor::Rgb(55, 55, 55),
            bash_message_bg: CellColor::Rgb(65, 60, 65),
            memory_bg: CellColor::Rgb(55, 65, 70),

            // Rate limit
            rate_limit_fill: CellColor::Rgb(177, 185, 249),
            rate_limit_empty: CellColor::Rgb(80, 83, 112),

            // Sub-agent colors
            subagent_colors: [
                CellColor::Rgb(220, 38, 38),    // red
                CellColor::Rgb(37, 99, 235),    // blue
                CellColor::Rgb(22, 163, 74),    // green
                CellColor::Rgb(202, 138, 4),    // yellow
                CellColor::Rgb(147, 51, 234),   // purple
                CellColor::Rgb(234, 88, 12),    // orange
                CellColor::Rgb(219, 39, 119),   // pink
                CellColor::Rgb(8, 145, 178),    // cyan
            ],

            // Rainbow
            rainbow: [
                CellColor::Rgb(235, 95, 87),    // red
                CellColor::Rgb(245, 139, 87),   // orange
                CellColor::Rgb(250, 195, 95),   // yellow
                CellColor::Rgb(145, 200, 130),  // green
                CellColor::Rgb(130, 170, 220),  // blue
                CellColor::Rgb(155, 130, 200),  // indigo
                CellColor::Rgb(200, 130, 180),  // violet
            ],
            rainbow_shimmer: [
                CellColor::Rgb(250, 155, 147),
                CellColor::Rgb(255, 185, 137),
                CellColor::Rgb(255, 225, 155),
                CellColor::Rgb(185, 230, 180),
                CellColor::Rgb(180, 205, 240),
                CellColor::Rgb(195, 180, 230),
                CellColor::Rgb(230, 180, 210),
            ],
        }
    }

    // ── Light Theme — JS exact values from `tU5` ─────────────────────
    fn light() -> Self {
        Self {
            is_dark: false,
            syntax_theme_override: None,
            fg: CellColor::Rgb(0, 0, 0),
            bg: CellColor::Reset,
            dim: CellColor::Rgb(102, 102, 102),
            accent: CellColor::Rgb(87, 105, 247),
            inverse_text: CellColor::Rgb(255, 255, 255),
            subtle: CellColor::Rgb(175, 175, 175),

            user_msg: CellColor::Rgb(0, 0, 0),
            assistant_msg: CellColor::Rgb(0, 0, 0),
            claude: CellColor::Rgb(215, 119, 87),
            claude_shimmer: CellColor::Rgb(245, 149, 117),
            claude_blue: CellColor::Rgb(87, 105, 247),
            claude_blue_shimmer: CellColor::Rgb(117, 135, 255),

            tool_name: CellColor::Rgb(215, 119, 87),
            bash_border: CellColor::Rgb(255, 0, 135),

            error: CellColor::Rgb(171, 43, 63),
            success: CellColor::Rgb(44, 122, 57),
            warning: CellColor::Rgb(150, 108, 30),
            warning_shimmer: CellColor::Rgb(180, 138, 60),
            inactive: CellColor::Rgb(102, 102, 102),
            inactive_shimmer: CellColor::Rgb(132, 132, 132),

            diff_add: CellColor::Rgb(105, 219, 124),
            diff_del: CellColor::Rgb(255, 168, 180),
            diff_added_bg: CellColor::Rgb(105, 219, 124),
            diff_removed_bg: CellColor::Rgb(255, 168, 180),
            diff_added_dimmed: CellColor::Rgb(199, 225, 203),
            diff_removed_dimmed: CellColor::Rgb(253, 210, 216),
            diff_added_word: CellColor::Rgb(47, 157, 68),
            diff_removed_word: CellColor::Rgb(209, 69, 75),

            permission_border: CellColor::Rgb(87, 105, 247),
            permission: CellColor::Rgb(87, 105, 247),
            permission_shimmer: CellColor::Rgb(117, 135, 255),

            auto_accept: CellColor::Rgb(135, 0, 255),
            fast_mode: CellColor::Rgb(200, 80, 0),
            fast_mode_shimmer: CellColor::Rgb(230, 110, 30),
            plan_mode: CellColor::Rgb(40, 120, 110),
            ide: CellColor::Rgb(50, 100, 170),

            status_bg: CellColor::Rgb(240, 240, 240),
            status_fg: CellColor::Rgb(0, 0, 0),

            code_bg: CellColor::Rgb(245, 245, 245),
            code_fg: CellColor::Rgb(0, 0, 0),
            code_text: CellColor::Rgb(0, 0, 0),
            code_border: CellColor::Rgb(200, 200, 200),
            code_language: CellColor::Rgb(102, 102, 102),

            input_bg: CellColor::Reset,
            input_border: CellColor::Rgb(136, 136, 136),
            input_border_shimmer: CellColor::Rgb(166, 166, 166),
            cursor: CellColor::Rgb(87, 105, 247),

            diff_added: CellColor::Rgb(105, 219, 124),
            diff_removed: CellColor::Rgb(255, 168, 180),
            diff_context: CellColor::Rgb(102, 102, 102),
            diff_header: CellColor::Rgb(87, 105, 247),

            header: CellColor::Rgb(215, 119, 87),
            header_bg: CellColor::Reset,
            spinner: CellColor::Rgb(215, 119, 87),

            border: CellColor::Rgb(200, 200, 200),
            border_focused: CellColor::Rgb(87, 105, 247),

            selection_bg: CellColor::Rgb(181, 211, 255),
            selection_fg: CellColor::Rgb(0, 0, 0),

            tab_active: CellColor::Rgb(87, 105, 247),
            tab_inactive: CellColor::Rgb(102, 102, 102),

            link: CellColor::Rgb(87, 105, 247),
            separator: CellColor::Rgb(200, 200, 200),

            placeholder: CellColor::Rgb(102, 102, 102),
            suggestion: CellColor::Rgb(87, 105, 247),
            remember: CellColor::Rgb(87, 105, 247),

            badge_bg: CellColor::Rgb(181, 211, 255),
            badge_fg: CellColor::Rgb(0, 0, 0),

            merged: CellColor::Rgb(135, 0, 255),

            brief_label_you: CellColor::Rgb(87, 105, 247),
            brief_label_claude: CellColor::Rgb(215, 119, 87),

            professional_blue: CellColor::Rgb(80, 120, 180),
            chrome_yellow: CellColor::Rgb(251, 188, 4),

            user_message_bg: CellColor::Rgb(240, 240, 240),
            bash_message_bg: CellColor::Rgb(250, 245, 250),
            memory_bg: CellColor::Rgb(230, 245, 250),

            rate_limit_fill: CellColor::Rgb(87, 105, 247),
            rate_limit_empty: CellColor::Rgb(39, 47, 111),

            // Sub-agent colors (same across themes)
            subagent_colors: [
                CellColor::Rgb(220, 38, 38),
                CellColor::Rgb(37, 99, 235),
                CellColor::Rgb(22, 163, 74),
                CellColor::Rgb(202, 138, 4),
                CellColor::Rgb(147, 51, 234),
                CellColor::Rgb(234, 88, 12),
                CellColor::Rgb(219, 39, 119),
                CellColor::Rgb(8, 145, 178),
            ],

            rainbow: [
                CellColor::Rgb(235, 95, 87),
                CellColor::Rgb(245, 139, 87),
                CellColor::Rgb(250, 195, 95),
                CellColor::Rgb(145, 200, 130),
                CellColor::Rgb(130, 170, 220),
                CellColor::Rgb(155, 130, 200),
                CellColor::Rgb(200, 130, 180),
            ],
            rainbow_shimmer: [
                CellColor::Rgb(250, 155, 147),
                CellColor::Rgb(255, 185, 137),
                CellColor::Rgb(255, 225, 155),
                CellColor::Rgb(185, 230, 180),
                CellColor::Rgb(180, 205, 240),
                CellColor::Rgb(195, 180, 230),
                CellColor::Rgb(230, 180, 210),
            ],
        }
    }

    // ── Dark Daltonized — JS exact values from `Yd5` ─────────────────
    fn dark_daltonized() -> Self {
        let mut t = Self::dark();
        // Override colorblind-specific tokens
        t.claude = CellColor::Rgb(255, 153, 51);          // orange
        t.claude_shimmer = CellColor::Rgb(255, 183, 81);
        t.bash_border = CellColor::Rgb(51, 153, 255);     // blue
        t.permission = CellColor::Rgb(153, 204, 255);     // light blue
        t.permission_border = CellColor::Rgb(153, 204, 255);
        t.permission_shimmer = CellColor::Rgb(183, 224, 255);
        t.success = CellColor::Rgb(51, 153, 255);          // blue instead of green
        t.error = CellColor::Rgb(255, 102, 102);            // bright red
        t.warning = CellColor::Rgb(255, 204, 0);            // bright yellow
        t.warning_shimmer = CellColor::Rgb(255, 234, 50);
        t.diff_add = CellColor::Rgb(0, 68, 102);            // dark blue
        t.diff_del = CellColor::Rgb(102, 0, 0);             // dark red
        t.diff_added_bg = CellColor::Rgb(0, 68, 102);
        t.diff_removed_bg = CellColor::Rgb(102, 0, 0);
        t.diff_added_dimmed = CellColor::Rgb(40, 80, 100);
        t.diff_removed_dimmed = CellColor::Rgb(90, 40, 40);
        t.diff_added_word = CellColor::Rgb(0, 119, 179);    // blue
        t.diff_removed_word = CellColor::Rgb(179, 0, 0);    // red
        t.diff_added = CellColor::Rgb(0, 68, 102);
        t.diff_removed = CellColor::Rgb(102, 0, 0);
        t.tool_name = CellColor::Rgb(255, 153, 51);
        t.header = CellColor::Rgb(255, 153, 51);
        t.spinner = CellColor::Rgb(255, 153, 51);
        t.brief_label_claude = CellColor::Rgb(255, 153, 51);
        t.auto_accept = CellColor::Rgb(175, 135, 255);
        t
    }

    // ── Light Daltonized — JS exact values from `qd5` ────────────────
    fn light_daltonized() -> Self {
        let mut t = Self::light();
        t.claude = CellColor::Rgb(255, 153, 51);            // orange
        t.claude_shimmer = CellColor::Rgb(255, 183, 81);
        t.bash_border = CellColor::Rgb(0, 102, 204);        // blue
        t.permission = CellColor::Rgb(51, 102, 255);
        t.permission_border = CellColor::Rgb(51, 102, 255);
        t.permission_shimmer = CellColor::Rgb(81, 132, 255);
        t.success = CellColor::Rgb(0, 102, 153);             // blue-teal
        t.error = CellColor::Rgb(204, 0, 0);                 // pure red
        t.warning = CellColor::Rgb(255, 153, 0);             // orange
        t.warning_shimmer = CellColor::Rgb(255, 183, 50);
        t.diff_add = CellColor::Rgb(153, 204, 255);          // blue
        t.diff_del = CellColor::Rgb(255, 204, 204);          // light red
        t.diff_added_bg = CellColor::Rgb(153, 204, 255);
        t.diff_removed_bg = CellColor::Rgb(255, 204, 204);
        t.diff_added_dimmed = CellColor::Rgb(180, 215, 240);
        t.diff_removed_dimmed = CellColor::Rgb(240, 215, 215);
        t.diff_added_word = CellColor::Rgb(51, 102, 204);
        t.diff_removed_word = CellColor::Rgb(153, 51, 51);
        t.diff_added = CellColor::Rgb(153, 204, 255);
        t.diff_removed = CellColor::Rgb(255, 204, 204);
        t.tool_name = CellColor::Rgb(255, 153, 51);
        t.header = CellColor::Rgb(255, 153, 51);
        t.spinner = CellColor::Rgb(255, 153, 51);
        t.brief_label_claude = CellColor::Rgb(255, 153, 51);
        t
    }

    // ── Dark ANSI — 16-color from `Ad5` ──────────────────────────────
    fn dark_ansi() -> Self {
        let mut t = Self::dark();
        // Override with ANSI colors for terminals that don't support truecolor
        t.fg = CellColor::BrightWhite;
        t.claude = CellColor::BrightRed;                 // ansi:redBright
        t.claude_shimmer = CellColor::BrightYellow;      // ansi:yellowBright
        t.claude_blue = CellColor::BrightBlue;
        t.claude_blue_shimmer = CellColor::BrightCyan;
        t.bash_border = CellColor::BrightMagenta;        // ansi:magentaBright
        t.permission = CellColor::BrightBlue;            // ansi:blueBright
        t.permission_border = CellColor::BrightBlue;
        t.permission_shimmer = CellColor::BrightCyan;
        t.inverse_text = CellColor::Black;
        t.inactive = CellColor::BrightWhite;                   // ansi:white (dim)
        t.inactive_shimmer = CellColor::BrightWhite;
        t.success = CellColor::BrightGreen;              // ansi:greenBright
        t.error = CellColor::BrightRed;                  // ansi:redBright
        t.warning = CellColor::BrightYellow;             // ansi:yellowBright
        t.warning_shimmer = CellColor::BrightYellow;
        t.diff_add = CellColor::BrightGreen;
        t.diff_del = CellColor::BrightRed;
        t.diff_added = CellColor::BrightGreen;
        t.diff_removed = CellColor::BrightRed;
        t.diff_added_bg = CellColor::BrightGreen;
        t.diff_removed_bg = CellColor::BrightRed;
        t.diff_added_word = CellColor::BrightGreen;
        t.diff_removed_word = CellColor::BrightRed;
        t.fast_mode = CellColor::BrightRed;
        t.fast_mode_shimmer = CellColor::BrightYellow;
        t.selection_bg = CellColor::BrightBlue;
        t.tool_name = CellColor::BrightRed;
        t.header = CellColor::BrightRed;
        t.spinner = CellColor::BrightRed;
        t.subtle = CellColor::BrightBlack;
        t.border = CellColor::BrightBlack;
        t.separator = CellColor::BrightBlack;
        t
    }

    // ── Light ANSI — 16-color from `eU5` ─────────────────────────────
    fn light_ansi() -> Self {
        let mut t = Self::light();
        t.fg = CellColor::Black;                        // ansi:black
        t.claude = CellColor::BrightRed;                 // ansi:redBright
        t.claude_shimmer = CellColor::BrightYellow;      // ansi:yellowBright
        t.claude_blue = CellColor::BrightBlue;
        t.claude_blue_shimmer = CellColor::BrightBlue;
        t.bash_border = CellColor::BrightMagenta;             // ansi:magenta
        t.permission = CellColor::BrightBlue;                  // ansi:blue
        t.permission_border = CellColor::BrightBlue;
        t.permission_shimmer = CellColor::BrightBlue;
        t.inverse_text = CellColor::BrightWhite;
        t.inactive = CellColor::BrightBlack;               // ansi:blackBright
        t.inactive_shimmer = CellColor::BrightBlack;
        t.success = CellColor::BrightGreen;
        t.error = CellColor::BrightRed;
        t.warning = CellColor::BrightYellow;
        t.warning_shimmer = CellColor::BrightYellow;
        t.diff_add = CellColor::BrightGreen;
        t.diff_del = CellColor::BrightRed;
        t.diff_added = CellColor::BrightGreen;
        t.diff_removed = CellColor::BrightRed;
        t.diff_added_bg = CellColor::BrightGreen;
        t.diff_removed_bg = CellColor::BrightRed;
        t.diff_added_word = CellColor::BrightGreen;
        t.diff_removed_word = CellColor::BrightRed;
        t.fast_mode = CellColor::BrightRed;
        t.fast_mode_shimmer = CellColor::BrightRed;
        t.selection_bg = CellColor::BrightBlue;
        t.tool_name = CellColor::BrightRed;
        t.header = CellColor::BrightRed;
        t.spinner = CellColor::BrightRed;
        t.subtle = CellColor::BrightBlack;
        t.border = CellColor::BrightBlack;
        t.separator = CellColor::BrightBlack;
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_theme_core_colors() {
        let colors = Theme::Dark.colors();
        assert_eq!(colors.fg, CellColor::Rgb(255, 255, 255));
        assert_eq!(colors.bg, CellColor::Reset);
        assert_eq!(colors.error, CellColor::Rgb(255, 107, 128));
    }

    #[test]
    fn light_theme_core_colors() {
        let colors = Theme::Light.colors();
        assert_eq!(colors.fg, CellColor::Rgb(0, 0, 0));
        assert_eq!(colors.accent, CellColor::Rgb(87, 105, 247));
    }

    #[test]
    fn dark_ansi_uses_ansi_colors() {
        let colors = Theme::DarkAnsi.colors();
        assert_eq!(colors.fg, CellColor::BrightWhite);
        assert_eq!(colors.claude, CellColor::BrightRed);
        assert_eq!(colors.success, CellColor::BrightGreen);
    }

    #[test]
    fn daltonized_overrides_diff_colors() {
        let colors = Theme::DarkDaltonized.colors();
        assert_eq!(colors.diff_add, CellColor::Rgb(0, 68, 102));
        assert_eq!(colors.diff_del, CellColor::Rgb(102, 0, 0));
    }

    #[test]
    fn subagent_colors_length() {
        let colors = Theme::Dark.colors();
        assert_eq!(colors.subagent_colors.len(), 8);
        assert_eq!(colors.rainbow.len(), 7);
        assert_eq!(colors.rainbow_shimmer.len(), 7);
    }
}

