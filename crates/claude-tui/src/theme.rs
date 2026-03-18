//! Theme definitions mapping UI elements to ratatui colors.
//!
//! Color values match the JS Claude Code TUI exactly (from `cli.js` module 20-tui.js).
//! Reference: `docs/claude-code/17-tui-js-complete.md` Section 4.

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
        }
    }
}

/// Concrete color mapping for every UI element.
///
/// Contains 80+ semantic tokens covering all areas of the TUI, matching the
/// JS version's color vocabulary exactly.
#[derive(Debug, Clone)]
pub struct ThemeColors {
    // ── Core palette ──────────────────────────────────────────────────
    /// Primary text color (JS: `text`).
    pub fg: Color,
    /// Background color (usually terminal default).
    pub bg: Color,
    /// Dimmed / secondary text (JS: `inactive`).
    pub dim: Color,
    /// Accent / highlight (borders, active elements) (JS: `background`).
    pub accent: Color,
    /// Text on colored backgrounds (JS: `inverseText`).
    pub inverse_text: Color,
    /// Very dim decorative text (JS: `subtle`).
    pub subtle: Color,

    // ── Message colors ────────────────────────────────────────────────
    /// User message text.
    pub user_msg: Color,
    /// Assistant message text.
    pub assistant_msg: Color,
    /// Claude brand color (JS: `claude`).
    pub claude: Color,
    /// Claude shimmer / streaming highlight (JS: `claudeShimmer`).
    pub claude_shimmer: Color,
    /// System spinner blue (JS: `claudeBlue_FOR_SYSTEM_SPINNER`).
    pub claude_blue: Color,
    /// System spinner shimmer (JS: `claudeBlueShimmer_FOR_SYSTEM_SPINNER`).
    pub claude_blue_shimmer: Color,

    // ── Tool rendering ────────────────────────────────────────────────
    /// Tool name / header.
    pub tool_name: Color,
    /// Bash tool border color (JS: `bashBorder`).
    pub bash_border: Color,

    // ── Status indicators ─────────────────────────────────────────────
    /// Error text (JS: `error`).
    pub error: Color,
    /// Success text (JS: `success`).
    pub success: Color,
    /// Warning text (JS: `warning`).
    pub warning: Color,
    /// Warning shimmer (JS: `warningShimmer`).
    pub warning_shimmer: Color,
    /// Inactive / disabled elements (JS: `inactive`).
    pub inactive: Color,
    /// Inactive shimmer (JS: `inactiveShimmer`).
    pub inactive_shimmer: Color,

    // ── Diff colors ───────────────────────────────────────────────────
    /// Diff addition background (JS: `diffAdded`).
    pub diff_add: Color,
    /// Diff deletion background (JS: `diffRemoved`).
    pub diff_del: Color,
    /// Diff added background tint (alias).
    pub diff_added_bg: Color,
    /// Diff removed background tint (alias).
    pub diff_removed_bg: Color,
    /// Diff added dimmed context (JS: `diffAddedDimmed`).
    pub diff_added_dimmed: Color,
    /// Diff removed dimmed context (JS: `diffRemovedDimmed`).
    pub diff_removed_dimmed: Color,
    /// Diff added word highlight (JS: `diffAddedWord`).
    pub diff_added_word: Color,
    /// Diff removed word highlight (JS: `diffRemovedWord`).
    pub diff_removed_word: Color,

    // ── Permission prompt ─────────────────────────────────────────────
    /// Permission prompt border (JS: `permission`).
    pub permission_border: Color,
    /// Permission prompt text (JS: `permission`).
    pub permission: Color,
    /// Permission shimmer (JS: `permissionShimmer`).
    pub permission_shimmer: Color,

    // ── Mode indicators ─────────────────────────────────────────────
    /// Auto-accept mode indicator (JS: `autoAccept`).
    pub auto_accept: Color,
    /// Fast mode indicator color (JS: `fastMode`).
    pub fast_mode: Color,
    /// Fast mode shimmer (JS: `fastModeShimmer`).
    pub fast_mode_shimmer: Color,
    /// Plan mode accent (JS: `planMode`).
    pub plan_mode: Color,
    /// IDE integration color (JS: `ide`).
    pub ide: Color,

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
    /// Input area border (JS: `promptBorder`).
    pub input_border: Color,
    /// Input border shimmer (JS: `promptBorderShimmer`).
    pub input_border_shimmer: Color,
    /// Cursor color.
    pub cursor: Color,

    // ── Diff (JS-named aliases) ────────────────────────────────────────
    /// Diff added line color (JS: diffAdded).
    pub diff_added: Color,
    /// Diff removed line color (JS: diffRemoved).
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
    /// Selected item background (JS: `selectionBackground`).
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
    /// Suggestion text color (JS: `suggestion`).
    pub suggestion: Color,
    /// Memory/remember feature color (JS: `remember`).
    pub remember: Color,

    // ── Badge / label ─────────────────────────────────────────────────
    /// Badge background (e.g., token count).
    pub badge_bg: Color,
    /// Badge foreground.
    pub badge_fg: Color,

    // ── Merged / PR status ────────────────────────────────────────────
    /// Merged status color (JS: `merged`).
    pub merged: Color,

    // ── Brief mode labels ─────────────────────────────────────────────
    /// Brief mode "You" label (JS: `briefLabelYou`).
    pub brief_label_you: Color,
    /// Brief mode "Claude" label (JS: `briefLabelClaude`).
    pub brief_label_claude: Color,

    // ── Professional / integration ────────────────────────────────────
    /// Professional features color (JS: `professionalBlue`).
    pub professional_blue: Color,
    /// Chrome integration color (JS: `chromeYellow`).
    pub chrome_yellow: Color,

    // ── Message backgrounds ───────────────────────────────────────────
    /// User message background (JS: `userMessageBackground`).
    pub user_message_bg: Color,
    /// Bash tool message background (JS: `bashMessageBackgroundColor`).
    pub bash_message_bg: Color,
    /// Memory feature background (JS: `memoryBackgroundColor`).
    pub memory_bg: Color,

    // ── Rate limit ────────────────────────────────────────────────────
    /// Rate limit bar fill (JS: `rate_limit_fill`).
    pub rate_limit_fill: Color,
    /// Rate limit bar empty (JS: `rate_limit_empty`).
    pub rate_limit_empty: Color,

    // ── Sub-agent palette (8 colors) ──────────────────────────────────
    pub subagent_colors: [Color; 8],

    // ── Rainbow shimmer (7 base + 7 shimmer) ──────────────────────────
    pub rainbow: [Color; 7],
    pub rainbow_shimmer: [Color; 7],
}

impl ThemeColors {
    // ── Dark Theme — JS exact values from `Kd5` ──────────────────────
    fn dark() -> Self {
        Self {
            // Core
            fg: Color::Rgb(255, 255, 255),        // text
            bg: Color::Reset,
            dim: Color::Rgb(153, 153, 153),        // inactive
            accent: Color::Rgb(0, 204, 204),       // background (cyan accent)
            inverse_text: Color::Rgb(0, 0, 0),
            subtle: Color::Rgb(80, 80, 80),

            // Messages
            user_msg: Color::Rgb(255, 255, 255),
            assistant_msg: Color::Rgb(255, 255, 255),
            claude: Color::Rgb(215, 119, 87),
            claude_shimmer: Color::Rgb(235, 159, 127),
            claude_blue: Color::Rgb(147, 165, 255),
            claude_blue_shimmer: Color::Rgb(177, 195, 255),

            // Tools
            tool_name: Color::Rgb(215, 119, 87),  // match claude color
            bash_border: Color::Rgb(253, 93, 177), // hot pink

            // Status
            error: Color::Rgb(255, 107, 128),      // salmon red
            success: Color::Rgb(78, 186, 101),      // green
            warning: Color::Rgb(255, 193, 7),       // gold
            warning_shimmer: Color::Rgb(255, 223, 57),
            inactive: Color::Rgb(153, 153, 153),
            inactive_shimmer: Color::Rgb(193, 193, 193),

            // Diff
            diff_add: Color::Rgb(34, 92, 43),
            diff_del: Color::Rgb(122, 41, 54),
            diff_added_bg: Color::Rgb(34, 92, 43),
            diff_removed_bg: Color::Rgb(122, 41, 54),
            diff_added_dimmed: Color::Rgb(71, 88, 74),
            diff_removed_dimmed: Color::Rgb(105, 72, 77),
            diff_added_word: Color::Rgb(56, 166, 96),
            diff_removed_word: Color::Rgb(179, 89, 107),

            // Permission
            permission_border: Color::Rgb(177, 185, 249),
            permission: Color::Rgb(177, 185, 249),     // periwinkle
            permission_shimmer: Color::Rgb(207, 215, 255),

            // Mode indicators
            auto_accept: Color::Rgb(175, 135, 255),     // purple
            fast_mode: Color::Rgb(255, 120, 20),         // orange
            fast_mode_shimmer: Color::Rgb(255, 165, 70),
            plan_mode: Color::Rgb(72, 150, 140),         // teal
            ide: Color::Rgb(71, 130, 200),

            // Status bar
            status_bg: Color::Rgb(80, 80, 80),
            status_fg: Color::Rgb(255, 255, 255),

            // Code blocks
            code_bg: Color::Rgb(30, 30, 46),
            code_fg: Color::Rgb(255, 255, 255),
            code_text: Color::Rgb(255, 255, 255),
            code_border: Color::Rgb(80, 80, 80),
            code_language: Color::Rgb(153, 153, 153),

            // Input
            input_bg: Color::Reset,
            input_border: Color::Rgb(136, 136, 136),      // promptBorder
            input_border_shimmer: Color::Rgb(166, 166, 166),
            cursor: Color::Rgb(0, 204, 204),

            // Diff aliases
            diff_added: Color::Rgb(34, 92, 43),
            diff_removed: Color::Rgb(122, 41, 54),
            diff_context: Color::Rgb(153, 153, 153),
            diff_header: Color::Rgb(0, 204, 204),

            // Header
            header: Color::Rgb(215, 119, 87),   // claude color for header
            header_bg: Color::Reset,

            // Spinner
            spinner: Color::Rgb(215, 119, 87),

            // Borders
            border: Color::Rgb(80, 80, 80),
            border_focused: Color::Rgb(0, 204, 204),

            // Selection
            selection_bg: Color::Rgb(38, 58, 94),
            selection_fg: Color::Rgb(255, 255, 255),

            // Tabs
            tab_active: Color::Rgb(0, 204, 204),
            tab_inactive: Color::Rgb(153, 153, 153),

            // Links
            link: Color::Rgb(147, 165, 255),

            // Separator
            separator: Color::Rgb(80, 80, 80),

            // Input extras
            placeholder: Color::Rgb(153, 153, 153),
            suggestion: Color::Rgb(177, 185, 249),
            remember: Color::Rgb(177, 185, 249),

            // Badge
            badge_bg: Color::Rgb(38, 58, 94),
            badge_fg: Color::Rgb(255, 255, 255),

            // Merged
            merged: Color::Rgb(175, 135, 255),

            // Brief labels
            brief_label_you: Color::Rgb(122, 180, 232),
            brief_label_claude: Color::Rgb(215, 119, 87),

            // Professional
            professional_blue: Color::Rgb(106, 155, 204),
            chrome_yellow: Color::Rgb(251, 188, 4),

            // Message backgrounds
            user_message_bg: Color::Rgb(55, 55, 55),
            bash_message_bg: Color::Rgb(65, 60, 65),
            memory_bg: Color::Rgb(55, 65, 70),

            // Rate limit
            rate_limit_fill: Color::Rgb(177, 185, 249),
            rate_limit_empty: Color::Rgb(80, 83, 112),

            // Sub-agent colors
            subagent_colors: [
                Color::Rgb(220, 38, 38),    // red
                Color::Rgb(37, 99, 235),    // blue
                Color::Rgb(22, 163, 74),    // green
                Color::Rgb(202, 138, 4),    // yellow
                Color::Rgb(147, 51, 234),   // purple
                Color::Rgb(234, 88, 12),    // orange
                Color::Rgb(219, 39, 119),   // pink
                Color::Rgb(8, 145, 178),    // cyan
            ],

            // Rainbow
            rainbow: [
                Color::Rgb(235, 95, 87),    // red
                Color::Rgb(245, 139, 87),   // orange
                Color::Rgb(250, 195, 95),   // yellow
                Color::Rgb(145, 200, 130),  // green
                Color::Rgb(130, 170, 220),  // blue
                Color::Rgb(155, 130, 200),  // indigo
                Color::Rgb(200, 130, 180),  // violet
            ],
            rainbow_shimmer: [
                Color::Rgb(250, 155, 147),
                Color::Rgb(255, 185, 137),
                Color::Rgb(255, 225, 155),
                Color::Rgb(185, 230, 180),
                Color::Rgb(180, 205, 240),
                Color::Rgb(195, 180, 230),
                Color::Rgb(230, 180, 210),
            ],
        }
    }

    // ── Light Theme — JS exact values from `tU5` ─────────────────────
    fn light() -> Self {
        Self {
            fg: Color::Rgb(0, 0, 0),
            bg: Color::Reset,
            dim: Color::Rgb(102, 102, 102),
            accent: Color::Rgb(87, 105, 247),
            inverse_text: Color::Rgb(255, 255, 255),
            subtle: Color::Rgb(175, 175, 175),

            user_msg: Color::Rgb(0, 0, 0),
            assistant_msg: Color::Rgb(0, 0, 0),
            claude: Color::Rgb(215, 119, 87),
            claude_shimmer: Color::Rgb(245, 149, 117),
            claude_blue: Color::Rgb(87, 105, 247),
            claude_blue_shimmer: Color::Rgb(117, 135, 255),

            tool_name: Color::Rgb(215, 119, 87),
            bash_border: Color::Rgb(255, 0, 135),

            error: Color::Rgb(171, 43, 63),
            success: Color::Rgb(44, 122, 57),
            warning: Color::Rgb(150, 108, 30),
            warning_shimmer: Color::Rgb(180, 138, 60),
            inactive: Color::Rgb(102, 102, 102),
            inactive_shimmer: Color::Rgb(132, 132, 132),

            diff_add: Color::Rgb(105, 219, 124),
            diff_del: Color::Rgb(255, 168, 180),
            diff_added_bg: Color::Rgb(105, 219, 124),
            diff_removed_bg: Color::Rgb(255, 168, 180),
            diff_added_dimmed: Color::Rgb(199, 225, 203),
            diff_removed_dimmed: Color::Rgb(253, 210, 216),
            diff_added_word: Color::Rgb(47, 157, 68),
            diff_removed_word: Color::Rgb(209, 69, 75),

            permission_border: Color::Rgb(87, 105, 247),
            permission: Color::Rgb(87, 105, 247),
            permission_shimmer: Color::Rgb(117, 135, 255),

            auto_accept: Color::Rgb(135, 0, 255),
            fast_mode: Color::Rgb(200, 80, 0),
            fast_mode_shimmer: Color::Rgb(230, 110, 30),
            plan_mode: Color::Rgb(40, 120, 110),
            ide: Color::Rgb(50, 100, 170),

            status_bg: Color::Rgb(240, 240, 240),
            status_fg: Color::Rgb(0, 0, 0),

            code_bg: Color::Rgb(245, 245, 245),
            code_fg: Color::Rgb(0, 0, 0),
            code_text: Color::Rgb(0, 0, 0),
            code_border: Color::Rgb(200, 200, 200),
            code_language: Color::Rgb(102, 102, 102),

            input_bg: Color::Reset,
            input_border: Color::Rgb(136, 136, 136),
            input_border_shimmer: Color::Rgb(166, 166, 166),
            cursor: Color::Rgb(87, 105, 247),

            diff_added: Color::Rgb(105, 219, 124),
            diff_removed: Color::Rgb(255, 168, 180),
            diff_context: Color::Rgb(102, 102, 102),
            diff_header: Color::Rgb(87, 105, 247),

            header: Color::Rgb(215, 119, 87),
            header_bg: Color::Reset,
            spinner: Color::Rgb(215, 119, 87),

            border: Color::Rgb(200, 200, 200),
            border_focused: Color::Rgb(87, 105, 247),

            selection_bg: Color::Rgb(181, 211, 255),
            selection_fg: Color::Rgb(0, 0, 0),

            tab_active: Color::Rgb(87, 105, 247),
            tab_inactive: Color::Rgb(102, 102, 102),

            link: Color::Rgb(87, 105, 247),
            separator: Color::Rgb(200, 200, 200),

            placeholder: Color::Rgb(102, 102, 102),
            suggestion: Color::Rgb(87, 105, 247),
            remember: Color::Rgb(87, 105, 247),

            badge_bg: Color::Rgb(181, 211, 255),
            badge_fg: Color::Rgb(0, 0, 0),

            merged: Color::Rgb(135, 0, 255),

            brief_label_you: Color::Rgb(87, 105, 247),
            brief_label_claude: Color::Rgb(215, 119, 87),

            professional_blue: Color::Rgb(80, 120, 180),
            chrome_yellow: Color::Rgb(251, 188, 4),

            user_message_bg: Color::Rgb(240, 240, 240),
            bash_message_bg: Color::Rgb(250, 245, 250),
            memory_bg: Color::Rgb(230, 245, 250),

            rate_limit_fill: Color::Rgb(87, 105, 247),
            rate_limit_empty: Color::Rgb(39, 47, 111),

            // Sub-agent colors (same across themes)
            subagent_colors: [
                Color::Rgb(220, 38, 38),
                Color::Rgb(37, 99, 235),
                Color::Rgb(22, 163, 74),
                Color::Rgb(202, 138, 4),
                Color::Rgb(147, 51, 234),
                Color::Rgb(234, 88, 12),
                Color::Rgb(219, 39, 119),
                Color::Rgb(8, 145, 178),
            ],

            rainbow: [
                Color::Rgb(235, 95, 87),
                Color::Rgb(245, 139, 87),
                Color::Rgb(250, 195, 95),
                Color::Rgb(145, 200, 130),
                Color::Rgb(130, 170, 220),
                Color::Rgb(155, 130, 200),
                Color::Rgb(200, 130, 180),
            ],
            rainbow_shimmer: [
                Color::Rgb(250, 155, 147),
                Color::Rgb(255, 185, 137),
                Color::Rgb(255, 225, 155),
                Color::Rgb(185, 230, 180),
                Color::Rgb(180, 205, 240),
                Color::Rgb(195, 180, 230),
                Color::Rgb(230, 180, 210),
            ],
        }
    }

    // ── Dark Daltonized — JS exact values from `Yd5` ─────────────────
    fn dark_daltonized() -> Self {
        let mut t = Self::dark();
        // Override colorblind-specific tokens
        t.claude = Color::Rgb(255, 153, 51);          // orange
        t.claude_shimmer = Color::Rgb(255, 183, 81);
        t.bash_border = Color::Rgb(51, 153, 255);     // blue
        t.permission = Color::Rgb(153, 204, 255);     // light blue
        t.permission_border = Color::Rgb(153, 204, 255);
        t.permission_shimmer = Color::Rgb(183, 224, 255);
        t.success = Color::Rgb(51, 153, 255);          // blue instead of green
        t.error = Color::Rgb(255, 102, 102);            // bright red
        t.warning = Color::Rgb(255, 204, 0);            // bright yellow
        t.warning_shimmer = Color::Rgb(255, 234, 50);
        t.diff_add = Color::Rgb(0, 68, 102);            // dark blue
        t.diff_del = Color::Rgb(102, 0, 0);             // dark red
        t.diff_added_bg = Color::Rgb(0, 68, 102);
        t.diff_removed_bg = Color::Rgb(102, 0, 0);
        t.diff_added_dimmed = Color::Rgb(40, 80, 100);
        t.diff_removed_dimmed = Color::Rgb(90, 40, 40);
        t.diff_added_word = Color::Rgb(0, 119, 179);    // blue
        t.diff_removed_word = Color::Rgb(179, 0, 0);    // red
        t.diff_added = Color::Rgb(0, 68, 102);
        t.diff_removed = Color::Rgb(102, 0, 0);
        t.tool_name = Color::Rgb(255, 153, 51);
        t.header = Color::Rgb(255, 153, 51);
        t.spinner = Color::Rgb(255, 153, 51);
        t.brief_label_claude = Color::Rgb(255, 153, 51);
        t.auto_accept = Color::Rgb(175, 135, 255);
        t
    }

    // ── Light Daltonized — JS exact values from `qd5` ────────────────
    fn light_daltonized() -> Self {
        let mut t = Self::light();
        t.claude = Color::Rgb(255, 153, 51);            // orange
        t.claude_shimmer = Color::Rgb(255, 183, 81);
        t.bash_border = Color::Rgb(0, 102, 204);        // blue
        t.permission = Color::Rgb(51, 102, 255);
        t.permission_border = Color::Rgb(51, 102, 255);
        t.permission_shimmer = Color::Rgb(81, 132, 255);
        t.success = Color::Rgb(0, 102, 153);             // blue-teal
        t.error = Color::Rgb(204, 0, 0);                 // pure red
        t.warning = Color::Rgb(255, 153, 0);             // orange
        t.warning_shimmer = Color::Rgb(255, 183, 50);
        t.diff_add = Color::Rgb(153, 204, 255);          // blue
        t.diff_del = Color::Rgb(255, 204, 204);          // light red
        t.diff_added_bg = Color::Rgb(153, 204, 255);
        t.diff_removed_bg = Color::Rgb(255, 204, 204);
        t.diff_added_dimmed = Color::Rgb(180, 215, 240);
        t.diff_removed_dimmed = Color::Rgb(240, 215, 215);
        t.diff_added_word = Color::Rgb(51, 102, 204);
        t.diff_removed_word = Color::Rgb(153, 51, 51);
        t.diff_added = Color::Rgb(153, 204, 255);
        t.diff_removed = Color::Rgb(255, 204, 204);
        t.tool_name = Color::Rgb(255, 153, 51);
        t.header = Color::Rgb(255, 153, 51);
        t.spinner = Color::Rgb(255, 153, 51);
        t.brief_label_claude = Color::Rgb(255, 153, 51);
        t
    }

    // ── Dark ANSI — 16-color from `Ad5` ──────────────────────────────
    fn dark_ansi() -> Self {
        let mut t = Self::dark();
        // Override with ANSI colors for terminals that don't support truecolor
        t.fg = Color::White;
        t.claude = Color::LightRed;                 // ansi:redBright
        t.claude_shimmer = Color::LightYellow;      // ansi:yellowBright
        t.claude_blue = Color::LightBlue;
        t.claude_blue_shimmer = Color::LightCyan;
        t.bash_border = Color::LightMagenta;        // ansi:magentaBright
        t.permission = Color::LightBlue;            // ansi:blueBright
        t.permission_border = Color::LightBlue;
        t.permission_shimmer = Color::LightCyan;
        t.inverse_text = Color::Black;
        t.inactive = Color::White;                   // ansi:white (dim)
        t.inactive_shimmer = Color::White;
        t.success = Color::LightGreen;              // ansi:greenBright
        t.error = Color::LightRed;                  // ansi:redBright
        t.warning = Color::LightYellow;             // ansi:yellowBright
        t.warning_shimmer = Color::LightYellow;
        t.diff_add = Color::Green;
        t.diff_del = Color::Red;
        t.diff_added = Color::Green;
        t.diff_removed = Color::Red;
        t.diff_added_bg = Color::Green;
        t.diff_removed_bg = Color::Red;
        t.diff_added_word = Color::LightGreen;
        t.diff_removed_word = Color::LightRed;
        t.fast_mode = Color::LightRed;
        t.fast_mode_shimmer = Color::LightYellow;
        t.selection_bg = Color::Blue;
        t.tool_name = Color::LightRed;
        t.header = Color::LightRed;
        t.spinner = Color::LightRed;
        t.subtle = Color::DarkGray;
        t.border = Color::DarkGray;
        t.separator = Color::DarkGray;
        t
    }

    // ── Light ANSI — 16-color from `eU5` ─────────────────────────────
    fn light_ansi() -> Self {
        let mut t = Self::light();
        t.fg = Color::Black;                        // ansi:black
        t.claude = Color::LightRed;                 // ansi:redBright
        t.claude_shimmer = Color::LightYellow;      // ansi:yellowBright
        t.claude_blue = Color::Blue;
        t.claude_blue_shimmer = Color::LightBlue;
        t.bash_border = Color::Magenta;             // ansi:magenta
        t.permission = Color::Blue;                  // ansi:blue
        t.permission_border = Color::Blue;
        t.permission_shimmer = Color::LightBlue;
        t.inverse_text = Color::White;
        t.inactive = Color::DarkGray;               // ansi:blackBright
        t.inactive_shimmer = Color::DarkGray;
        t.success = Color::Green;
        t.error = Color::Red;
        t.warning = Color::Yellow;
        t.warning_shimmer = Color::LightYellow;
        t.diff_add = Color::Green;
        t.diff_del = Color::Red;
        t.diff_added = Color::Green;
        t.diff_removed = Color::Red;
        t.diff_added_bg = Color::Green;
        t.diff_removed_bg = Color::Red;
        t.diff_added_word = Color::LightGreen;
        t.diff_removed_word = Color::LightRed;
        t.fast_mode = Color::Red;
        t.fast_mode_shimmer = Color::LightRed;
        t.selection_bg = Color::LightBlue;
        t.tool_name = Color::LightRed;
        t.header = Color::LightRed;
        t.spinner = Color::LightRed;
        t.subtle = Color::Gray;
        t.border = Color::Gray;
        t.separator = Color::Gray;
        t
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
            assert_ne!(
                colors.fg, colors.bg,
                "fg and bg should differ for {:?}",
                theme
            );
        }
    }

    #[test]
    fn dark_theme_exact_js_colors() {
        let c = Theme::Dark.colors();
        assert_eq!(c.claude, Color::Rgb(215, 119, 87));
        assert_eq!(c.claude_shimmer, Color::Rgb(235, 159, 127));
        assert_eq!(c.bash_border, Color::Rgb(253, 93, 177));
        assert_eq!(c.permission, Color::Rgb(177, 185, 249));
        assert_eq!(c.error, Color::Rgb(255, 107, 128));
        assert_eq!(c.success, Color::Rgb(78, 186, 101));
        assert_eq!(c.warning, Color::Rgb(255, 193, 7));
        assert_eq!(c.auto_accept, Color::Rgb(175, 135, 255));
        assert_eq!(c.fast_mode, Color::Rgb(255, 120, 20));
        assert_eq!(c.plan_mode, Color::Rgb(72, 150, 140));
        assert_eq!(c.selection_bg, Color::Rgb(38, 58, 94));
        assert_eq!(c.user_message_bg, Color::Rgb(55, 55, 55));
        assert_eq!(c.bash_message_bg, Color::Rgb(65, 60, 65));
        assert_eq!(c.diff_added_word, Color::Rgb(56, 166, 96));
        assert_eq!(c.diff_removed_word, Color::Rgb(179, 89, 107));
    }

    #[test]
    fn light_theme_exact_js_colors() {
        let c = Theme::Light.colors();
        assert_eq!(c.fg, Color::Rgb(0, 0, 0));
        assert_eq!(c.error, Color::Rgb(171, 43, 63));
        assert_eq!(c.success, Color::Rgb(44, 122, 57));
        assert_eq!(c.warning, Color::Rgb(150, 108, 30));
        assert_eq!(c.diff_added_word, Color::Rgb(47, 157, 68));
        assert_eq!(c.diff_removed_word, Color::Rgb(209, 69, 75));
        assert_eq!(c.selection_bg, Color::Rgb(181, 211, 255));
        assert_eq!(c.user_message_bg, Color::Rgb(240, 240, 240));
    }

    #[test]
    fn dark_daltonized_uses_blue_not_green() {
        let c = Theme::DarkDaltonized.colors();
        assert_eq!(c.claude, Color::Rgb(255, 153, 51));
        assert_eq!(c.bash_border, Color::Rgb(51, 153, 255));
        assert_eq!(c.success, Color::Rgb(51, 153, 255));
        assert_eq!(c.diff_added_word, Color::Rgb(0, 119, 179));
        assert_eq!(c.diff_removed_word, Color::Rgb(179, 0, 0));
    }

    #[test]
    fn light_daltonized_uses_blue_not_green() {
        let c = Theme::LightDaltonized.colors();
        assert_eq!(c.claude, Color::Rgb(255, 153, 51));
        assert_eq!(c.bash_border, Color::Rgb(0, 102, 204));
        assert_eq!(c.success, Color::Rgb(0, 102, 153));
        assert_eq!(c.diff_added_word, Color::Rgb(51, 102, 204));
    }

    #[test]
    fn dark_ansi_uses_16_colors() {
        let c = Theme::DarkAnsi.colors();
        assert_eq!(c.claude, Color::LightRed);
        assert_eq!(c.bash_border, Color::LightMagenta);
        assert_eq!(c.permission, Color::LightBlue);
        assert_eq!(c.success, Color::LightGreen);
        assert_eq!(c.error, Color::LightRed);
    }

    #[test]
    fn light_ansi_uses_16_colors() {
        let c = Theme::LightAnsi.colors();
        assert_eq!(c.claude, Color::LightRed);
        assert_eq!(c.bash_border, Color::Magenta);
        assert_eq!(c.permission, Color::Blue);
        assert_eq!(c.fg, Color::Black);
    }

    #[test]
    fn default_theme_is_dark() {
        assert_eq!(Theme::default(), Theme::Dark);
    }

    #[test]
    fn auto_theme_resolves_to_dark_or_light() {
        let colors = Theme::Auto.colors();
        assert_ne!(colors.fg, colors.bg);
    }

    #[test]
    fn subagent_colors_has_8_entries() {
        let c = Theme::Dark.colors();
        assert_eq!(c.subagent_colors.len(), 8);
    }

    #[test]
    fn rainbow_has_7_entries() {
        let c = Theme::Dark.colors();
        assert_eq!(c.rainbow.len(), 7);
        assert_eq!(c.rainbow_shimmer.len(), 7);
    }

    #[test]
    fn semantic_tokens_count() {
        let colors = Theme::Dark.colors();
        // Access key fields to ensure they compile (80+ fields).
        let _fields = [
            colors.fg, colors.bg, colors.dim, colors.accent,
            colors.inverse_text, colors.subtle,
            colors.user_msg, colors.assistant_msg, colors.claude, colors.claude_shimmer,
            colors.claude_blue, colors.claude_blue_shimmer,
            colors.tool_name, colors.bash_border,
            colors.error, colors.success, colors.warning, colors.warning_shimmer,
            colors.inactive, colors.inactive_shimmer,
            colors.diff_add, colors.diff_del, colors.diff_added_bg, colors.diff_removed_bg,
            colors.diff_added_dimmed, colors.diff_removed_dimmed,
            colors.diff_added_word, colors.diff_removed_word,
            colors.permission_border, colors.permission, colors.permission_shimmer,
            colors.auto_accept, colors.fast_mode, colors.fast_mode_shimmer,
            colors.plan_mode, colors.ide,
            colors.status_bg, colors.status_fg,
            colors.code_bg, colors.code_fg, colors.code_text, colors.code_border, colors.code_language,
            colors.input_bg, colors.input_border, colors.input_border_shimmer, colors.cursor,
            colors.diff_added, colors.diff_removed, colors.diff_context, colors.diff_header,
            colors.header, colors.header_bg, colors.spinner,
            colors.border, colors.border_focused,
            colors.selection_bg, colors.selection_fg,
            colors.tab_active, colors.tab_inactive,
            colors.link, colors.separator,
            colors.placeholder, colors.suggestion, colors.remember,
            colors.badge_bg, colors.badge_fg,
            colors.merged,
            colors.brief_label_you, colors.brief_label_claude,
            colors.professional_blue, colors.chrome_yellow,
            colors.user_message_bg, colors.bash_message_bg, colors.memory_bg,
            colors.rate_limit_fill, colors.rate_limit_empty,
        ];
        assert!(_fields.len() >= 50);
    }
}
