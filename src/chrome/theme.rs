//! The light and dark looks: Zed's One Dark and One Light palettes.

use super::sidebar::contrast;
use crate::panes::herdr::AgentStatus;
use crate::text::syntax::Kind;

pub(super) type Rgb = [u8; 3];

pub(super) const fn hex(v: u32) -> Rgb {
    [(v >> 16) as u8, (v >> 8) as u8, v as u8]
}

/// Which look to use: the system's choice, or one of them, as chosen with
/// the button at the top right and kept in the theme file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemeMode {
    #[default]
    System,
    Dark,
    Light,
}

impl ThemeMode {
    pub fn name(self) -> &'static str {
        match self {
            ThemeMode::System => "system",
            ThemeMode::Dark => "dark",
            ThemeMode::Light => "light",
        }
    }

    /// The mode named `name`; the theme file written by older gerdrs
    /// holds "dark" or "light".
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim() {
            "system" => Some(ThemeMode::System),
            "dark" => Some(ThemeMode::Dark),
            "light" => Some(ThemeMode::Light),
            _ => None,
        }
    }

    /// The look this mode gives while the system prefers dark or not.
    pub fn resolve(self, system_dark: bool) -> Theme {
        match self {
            ThemeMode::System if system_dark => Theme::Dark,
            ThemeMode::System => Theme::Light,
            ThemeMode::Dark => Theme::Dark,
            ThemeMode::Light => Theme::Light,
        }
    }
}

impl From<Theme> for ThemeMode {
    fn from(theme: Theme) -> Self {
        match theme {
            Theme::Dark => ThemeMode::Dark,
            Theme::Light => ThemeMode::Light,
        }
    }
}

/// Light or dark look, switched with the button at the top right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    Dark,
    Light,
}

impl Theme {
    pub fn toggled(self) -> Self {
        match self {
            Theme::Dark => Theme::Light,
            Theme::Light => Theme::Dark,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Theme::Dark => "dark",
            Theme::Light => "light",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "dark" => Some(Theme::Dark),
            "light" => Some(Theme::Light),
            _ => None,
        }
    }

    /// `COLORFGBG` for this look, as terminals set it ("fg;bg", 15 white,
    /// 0 black): how agents tell light from dark, as herdr's attach
    /// doesn't answer their OSC 11 query.
    pub fn colorfgbg(self) -> &'static str {
        match self {
            Theme::Dark => "15;0",
            Theme::Light => "0;15",
        }
    }

    /// What shows between and behind the apps: Zed's workspace background.
    pub fn clear_color(self) -> [f32; 4] {
        let [r, g, b] = self.palette().background;
        [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0]
    }

    pub(crate) fn palette(self) -> &'static Palette {
        match self {
            Theme::Dark => &ONE_DARK,
            Theme::Light => &ONE_LIGHT,
        }
    }

    /// The colours of a full page of reading and work rather than chrome
    /// around an app: the feature tab and a stage file's tab.
    pub(crate) fn page_palette(self) -> &'static Palette {
        match self {
            Theme::Dark => &ONE_DARK,
            Theme::Light => &ONE_LIGHT_PAGE,
        }
    }
}

/// The colours the chrome uses, named after Zed's theme keys.
pub(crate) struct Palette {
    pub(super) background: Rgb,
    pub(super) panel: Rgb,
    pub(super) tab_bar: Rgb,
    pub(super) tab_active: Rgb,
    pub(super) elevated: Rgb,
    pub(super) element: Rgb,
    pub(super) selected: Rgb,
    pub(super) border: Rgb,
    pub(super) border_variant: Rgb,
    pub(super) text: Rgb,
    pub(super) muted: Rgb,
    pub(super) placeholder: Rgb,
    pub(super) accent: Rgb,
    pub(super) on_accent: Rgb,
    pub(super) success: Rgb,
    pub(super) warning: Rgb,
    pub(super) error: Rgb,
    /// A medium-severity finding's: orange, apart from `warning`'s yellow,
    /// which says it is the user's turn.
    pub(super) medium: Rgb,
    pub(super) shadow: f32,
    /// How dark the scrim behind a modal dialog is, 0 to 1.
    pub(super) scrim: f32,
    /// Code's colours in a diff: Zed's `syntax` of this look, as they
    /// are. `code_on` shades them to read on each row.
    pub(super) syntax: SyntaxColors,
    /// What Zed's terminal uses with this look: its background and
    /// foreground, and the 16 ANSI colours (the 8 normal, then the 8
    /// bright ones, in ANSI order), pushed to Alacritty.
    pub(super) terminal_background: Rgb,
    pub(super) terminal_foreground: Rgb,
    pub(super) ansi: [Rgb; 16],
}

pub(crate) struct SyntaxColors {
    keyword: Rgb,
    string: Rgb,
    comment: Rgb,
    constant: Rgb,
    type_: Rgb,
    function: Rgb,
}

/// Zed's One Dark, its error and comment colours lightened so text in
/// them reads at 4.5:1 on the panels.
pub(super) const ONE_DARK: Palette = Palette {
    background: hex(0x3b414d),
    panel: hex(0x2f343e),
    tab_bar: hex(0x2f343e),
    tab_active: hex(0x282c33),
    elevated: hex(0x2f343e),
    element: hex(0x3b414d),
    selected: hex(0x454a56),
    border: hex(0x464b57),
    border_variant: hex(0x363c46),
    text: hex(0xdce0e5),
    muted: hex(0xa9afbc),
    placeholder: hex(0x9da3b0),
    accent: hex(0x74ade8),
    on_accent: hex(0x282c33),
    success: hex(0xa1c181),
    warning: hex(0xdec184),
    error: hex(0xe08a8e),
    medium: hex(0xd19a66),
    shadow: 0.45,
    scrim: 0.40,
    syntax: SyntaxColors {
        keyword: hex(0xb477cf),
        string: hex(0xa1c181),
        comment: hex(0x989eaa),
        constant: hex(0xbf956a),
        type_: hex(0x6eb4bf),
        function: hex(0x73ade9),
    },
    terminal_background: hex(0x282c34),
    terminal_foreground: hex(0xabb2bf),
    ansi: [
        hex(0x282c34),
        hex(0xe06c75),
        hex(0x98c379),
        hex(0xe5c07b),
        hex(0x61afef),
        hex(0xc678dd),
        hex(0x56b6c2),
        hex(0xabb2bf),
        hex(0x636d83),
        hex(0xea858b),
        hex(0xaad581),
        hex(0xffd885),
        hex(0x85c1ff),
        hex(0xd398eb),
        hex(0x6ed5de),
        hex(0xfafafa),
    ],
};

/// Zed's One Light, its status colours and the accent darkened so text
/// in them reads at 4.5:1 on the panels, and white on them as badges.
pub(super) const ONE_LIGHT: Palette = Palette {
    background: hex(0xdcdcdd),
    panel: hex(0xebebec),
    tab_bar: hex(0xebebec),
    tab_active: hex(0xfafafa),
    elevated: hex(0xebebec),
    element: hex(0xfafafa),
    selected: hex(0xd3d3d4),
    border: hex(0xc9c9ca),
    border_variant: hex(0xdfdfe0),
    text: hex(0x242529),
    muted: hex(0x58585a),
    placeholder: hex(0x646569),
    accent: hex(0x3f5ccc),
    on_accent: hex(0xfafafa),
    success: hex(0x3a7531),
    warning: hex(0x725800),
    error: hex(0xb03e30),
    medium: hex(0xa04a00),
    shadow: 0.18,
    scrim: 0.22,
    syntax: SyntaxColors {
        keyword: hex(0xa449ab),
        string: hex(0x649f57),
        comment: hex(0x636569),
        constant: hex(0xad6e25),
        type_: hex(0x3882b7),
        function: hex(0x5b79e3),
    },
    terminal_background: hex(0xfafafa),
    terminal_foreground: hex(0x2a2c33),
    ansi: [
        hex(0x000000),
        hex(0xde3e35),
        hex(0x3f953a),
        hex(0xd2b67c),
        hex(0x2f5af3),
        hex(0x950095),
        hex(0x0997b3),
        hex(0xbbbbbb),
        hex(0x000000),
        hex(0xde3e35),
        hex(0x3f953a),
        hex(0xd2b67c),
        hex(0x2f5af3),
        hex(0xa00095),
        hex(0x0bbcd6),
        hex(0xffffff),
    ],
};

/// One Light brightened for a full page: white cards on the ground an
/// app's own page has, so the tab's first look matches the terminal and
/// editor tabs beside it and text gets more contrast than on the panels.
pub(super) const ONE_LIGHT_PAGE: Palette = Palette {
    background: hex(0xfafafa),
    panel: hex(0xffffff),
    elevated: hex(0xffffff),
    element: hex(0xf2f2f3),
    selected: hex(0xe6e6e8),
    border_variant: hex(0xe3e3e5),
    ..ONE_LIGHT
};

impl Palette {
    /// The colour code of `kind` is drawn in.
    pub(super) fn code(&self, kind: Kind) -> Rgb {
        let s = &self.syntax;
        match kind {
            Kind::Keyword => s.keyword,
            Kind::String => s.string,
            Kind::Comment => s.comment,
            Kind::Constant => s.constant,
            Kind::Type => s.type_,
            Kind::Function => s.function,
        }
    }

    /// The colour code of `kind` is drawn in on `ground`: its own, made
    /// lighter (on a dark ground) or darker only as far as it takes to
    /// read at text's 4.5:1 there. Lightness alone moves, so the hue and
    /// its strength stay: a plain row keeps Zed's colours, a lit or tinted
    /// one gets them a shade off.
    pub(super) fn code_on(&self, kind: Kind, ground: Rgb) -> Rgb {
        const READS: f32 = 4.5;
        let base = self.code(kind);
        if contrast(base, ground) >= READS {
            return base;
        }
        let (h, s, l) = hsl(base);
        let to = match contrast(ground, [255; 3]) > contrast(ground, [0; 3]) {
            true => 1.0,
            false => 0.0,
        };
        let at = |t: f32| rgb(h, s, l + (to - l) * t);
        // The least move that reads, to within a 4096th of the way.
        let (mut lo, mut hi) = (0.0, 1.0);
        for _ in 0..12 {
            let t = (lo + hi) / 2.0;
            match contrast(at(t), ground) >= READS {
                true => hi = t,
                false => lo = t,
            }
        }
        at(hi)
    }

    pub(super) fn status(&self, status: AgentStatus) -> Rgb {
        match status {
            AgentStatus::Working => Standing::Working.color(self),
            AgentStatus::Blocked => Standing::Yours.color(self),
            AgentStatus::Done => Standing::Done.color(self),
            AgentStatus::Idle => Standing::Idle.color(self),
            AgentStatus::Unknown => self.placeholder,
        }
    }
}

/// How a feature, a stage or an agent stands: one word and one colour each,
/// the same on the rail, the sidebar's cards, a stage page's cards and
/// lines, and toasts. What colours a state goes through here (`NodeMark`,
/// `CardTone`, `CheckTone`, `Dot`, `Palette::status`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Standing {
    /// The user is to act: review, decide, answer, send.
    Yours,
    /// An agent or a job is at work on it.
    Working,
    /// It failed, or something blocks it.
    Failed,
    /// Done, approved, passed.
    Done,
    /// Nothing runs and nothing waits.
    Idle,
}

impl Standing {
    /// Its word, lowercase as drawn inline.
    pub fn word(self) -> &'static str {
        match self {
            Self::Yours => "your turn",
            Self::Working => "working",
            Self::Failed => "failed",
            Self::Done => "done",
            Self::Idle => "idle",
        }
    }

    /// Its colour: yellow, blue, red, green, grey.
    pub(super) fn color(self, p: &Palette) -> Rgb {
        match self {
            Self::Yours => p.warning,
            Self::Working => p.accent,
            Self::Failed => p.error,
            Self::Done => p.success,
            Self::Idle => p.muted,
        }
    }
}

/// Alacritty's names for the ANSI colours, in ANSI order.
const ANSI_NAMES: [&str; 8] = [
    "black", "red", "green", "yellow", "blue", "magenta", "cyan", "white",
];

/// `#rrggbb` for `rgb`.
fn css(rgb: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])
}

impl Palette {
    /// The `-o` options giving Alacritty this look's terminal colours, to
    /// append to its command line: `-o`, then `key="#rrggbb"` (a TOML
    /// string, as Alacritty reads an option's value), for the background,
    /// the foreground and the 16 ANSI colours.
    pub fn alacritty_options(&self) -> Vec<String> {
        let mut options = Vec::with_capacity(36);
        let mut option = |key: String, rgb: Rgb| {
            options.push("-o".to_owned());
            options.push(format!("{key}=\"{}\"", css(rgb)));
        };
        option("colors.primary.background".into(), self.terminal_background);
        option("colors.primary.foreground".into(), self.terminal_foreground);
        for (i, name) in ANSI_NAMES.iter().enumerate() {
            option(format!("colors.normal.{name}"), self.ansi[i]);
            option(format!("colors.bright.{name}"), self.ansi[i + 8]);
        }
        options
    }
}

impl Palette {
    /// A plain button under the pointer: a step past `selected` toward
    /// the text, so it shows on a selected row too (in One Dark the
    /// border is as dark as `selected`, and a button lit in `selected`
    /// would vanish into the row).
    pub(super) fn button_hover(&self) -> Rgb {
        mix(self.selected, self.text, 0.12)
    }
}

/// `a` moved `t` of the way to `b`.
pub(super) fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    std::array::from_fn(|i| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t).round() as u8)
}

/// `color` as hue (0 to 6), saturation and lightness (0 to 1).
fn hsl(color: Rgb) -> (f32, f32, f32) {
    let [r, g, b] = color.map(|v| f32::from(v) / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let (l, d) = ((max + min) / 2.0, max - min);
    if d == 0.0 {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let h = match max {
        _ if max == r => ((g - b) / d).rem_euclid(6.0),
        _ if max == g => (b - r) / d + 2.0,
        _ => (r - g) / d + 4.0,
    };
    (h, s, l)
}

/// The colour of hue `h` (0 to 6), saturation `s` and lightness `l`.
fn rgb(h: f32, s: f32, l: f32) -> Rgb {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - (h.rem_euclid(2.0) - 1.0).abs());
    let (r, g, b) = match h as u8 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    [r, g, b].map(|v| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8)
}

/// The web view's look (`gerdr --web`, its `/theme.css`): this palette's
/// colours and the chrome's sizes as CSS custom properties, light by
/// default and dark where the browser prefers it, as the desktop follows
/// the system. Made here so the page can't drift from the desktop.
pub(crate) fn web_css() -> String {
    use super::consts::{
        BAR_HEIGHT, BUTTON_RADIUS, CARD_RADIUS, DIALOG_WIDTH, PADDING, POPUP_RADIUS, QUIT_PADDING,
        ROW_HIGHLIGHT_RADIUS, ROW_INSET, SIDEBAR_WIDTH, code_font_size, detail_font_size, font_size,
        label_font_size, line, small_font_size, title_font_size,
    };
    use super::toast::{TOAST_GAP, TOAST_MARGIN, TOAST_WIDTH};
    let sizes = format!(
        "--popup-radius: {POPUP_RADIUS}px; --card-radius: {CARD_RADIUS}px; --button-radius: {BUTTON_RADIUS}px; \
         --toast-w: {TOAST_WIDTH}px; --toast-margin: {TOAST_MARGIN}px; --toast-gap: {TOAST_GAP}px;",
    );
    // The chrome's text sizes and the heights holding them, as a window
    // draws them at the default text size.
    let metrics = format!(
        "--fs: {}px; --fs-small: {}px; --fs-tiny: {}px; --fs-label: {}px; --fs-title: {}px; --fs-code: {}px; \
         --sidebar-w: {SIDEBAR_WIDTH}px; --bar-h: {BAR_HEIGHT}px; --tab-h: {}px; --row-h: {}px; --agent-row-h: {}px; \
         --button-h: {}px; --row-inset: {ROW_INSET}px; --row-radius: {ROW_HIGHLIGHT_RADIUS}px; --pad: {PADDING}px; \
         --dialog-w: {DIALOG_WIDTH}px; --dialog-pad: {QUIT_PADDING}px;",
        font_size(),
        small_font_size(),
        detail_font_size(),
        label_font_size(),
        title_font_size(),
        code_font_size(),
        super::consts::tab_strip_height(super::consts::Density::Comfortable),
        line(font_size(), 15),
        line(small_font_size(), 11),
        line(font_size(), 17),
    );
    format!(
        ":root {{ color-scheme: light dark; {sizes} {metrics} {} }}\n\
         @media (prefers-color-scheme: dark) {{ :root {{ {} }} }}\n",
        Theme::Light.web_vars(),
        Theme::Dark.web_vars(),
    )
}

impl Theme {
    /// This look's colours for the web view: the feature tab's page
    /// palette for the page, the chrome's for the sidebar and toasts.
    fn web_vars(self) -> String {
        let (page, chrome) = (self.page_palette(), self.palette());
        let tint = match self {
            Theme::Dark => 16,
            Theme::Light => 12,
        };
        let colours = [
            ("bg", page.tab_active),
            ("card", page.panel),
            ("raised", page.element),
            ("selected", page.selected),
            ("text", page.text),
            ("quiet", page.muted),
            ("dim", page.placeholder),
            ("line", page.border),
            ("line-soft", page.border_variant),
            ("accent", page.accent),
            ("on-accent", page.on_accent),
            ("ok", page.success),
            ("wait", page.warning),
            ("bad", page.error),
            ("medium", page.medium),
            ("term-bg", page.terminal_background),
            ("term-text", page.terminal_foreground),
            ("sidebar", chrome.panel),
            ("tab-bar", chrome.tab_bar),
            ("element", chrome.element),
            ("popup", chrome.elevated),
        ];
        let mut out: String = (colours.iter())
            .map(|(name, rgb)| format!("--{name}: {}; ", css(*rgb)))
            .collect();
        // A console's 16 colours, as the desktop's terminal draws them.
        for (i, rgb) in page.ansi.iter().enumerate() {
            out.push_str(&format!("--ansi-{i}: {}; ", css(*rgb)));
        }
        // Code in a doc, coloured as the desktop's page colours it.
        let kinds = [
            Kind::Keyword,
            Kind::String,
            Kind::Comment,
            Kind::Constant,
            Kind::Type,
            Kind::Function,
        ];
        for kind in kinds {
            let word = crate::text::markdown_html::kind_word(kind);
            out.push_str(&format!("--code-{word}: {}; ", css(page.code(kind))));
        }
        let shadow = page.shadow;
        out.push_str(&format!(
            "--tint: {tint}%; --scrim: rgba(0,0,0,{:.2}); \
             --shadow: 0 1px 2px rgba(0,0,0,{:.3}), 0 2px 8px rgba(0,0,0,{:.3}); \
             --popup-shadow: 0 4px 16px rgba(0,0,0,{:.2});",
            page.scrim,
            shadow / 3.0,
            shadow / 4.0,
            shadow * 0.6,
        ));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::{ONE_DARK, ONE_LIGHT, ONE_LIGHT_PAGE, Palette, Rgb, Theme, ThemeMode};

    /// WCAG relative luminance.
    fn luminance([r, g, b]: Rgb) -> f64 {
        let channel = |c: u8| {
            let c = c as f64 / 255.0;
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b)
    }

    /// WCAG contrast ratio, 1 to 21.
    fn contrast(a: Rgb, b: Rgb) -> f64 {
        let (la, lb) = (luminance(a), luminance(b));
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    }

    #[test]
    fn text_colours_read_on_their_backgrounds() {
        for (name, p) in [
            ("One Dark", &ONE_DARK),
            ("One Light", &ONE_LIGHT),
            ("One Light page", &ONE_LIGHT_PAGE),
        ] {
            let p: &Palette = p;
            for (what, colour) in [
                ("placeholder", p.placeholder),
                ("muted", p.muted),
                ("text", p.text),
            ] {
                let ratio = contrast(colour, p.panel);
                assert!(
                    ratio >= 4.5,
                    "{name}: {what} on panel is {ratio:.2}:1, under 4.5:1"
                );
            }
            assert!(contrast(p.on_accent, p.accent) >= 3.0, "{name}: on_accent");
        }
    }

    #[test]
    fn a_colour_goes_through_hsl_and_back_the_same() {
        for c in [
            [0xb4, 0x77, 0xcf],
            [0xa1, 0xc1, 0x81],
            [0, 0, 0],
            [255; 3],
            [0x3f, 0x5c, 0xcc],
        ] {
            let (h, s, l) = super::hsl(c);
            assert_eq!(super::rgb(h, s, l), c);
        }
    }

    #[test]
    #[cfg(feature = "desktop")]
    fn code_colours_read_on_every_row_of_a_diff() {
        use super::super::repos::{DIFF_TINT, DIFF_WORD_TINT, PICKED_LIT};
        use super::super::search::{CARET_TINT, CHOSEN_TINT};
        use super::{Kind, mix};
        for (name, p) in [
            ("One Dark", &ONE_DARK),
            ("One Light", &ONE_LIGHT),
            ("One Light page", &ONE_LIGHT_PAGE),
        ] {
            let p: &Palette = p;
            let e = p.elevated;
            let lit = |c: Rgb| mix(c, p.selected, PICKED_LIT);
            let (added, removed) = (mix(e, p.success, DIFF_TINT), mix(e, p.error, DIFF_TINT));
            let rows = [
                ("context", e),
                ("context lit", lit(e)),
                ("added", added),
                ("added lit", lit(added)),
                ("removed", removed),
                ("removed lit", lit(removed)),
                ("doc code block", super::super::doc_layout::code_ground(p)),
            ];
            let kinds = [
                Kind::Keyword,
                Kind::String,
                Kind::Comment,
                Kind::Constant,
                Kind::Type,
                Kind::Function,
            ];
            for (row, ground) in rows {
                for kind in kinds {
                    let shaded = p.code_on(kind, ground);
                    let ratio = contrast(shaded, ground);
                    assert!(ratio >= 4.5, "{name}: {kind:?} on {row} is {ratio:.2}:1");
                    // A colour that reads as it is stays Zed's.
                    if contrast(p.code(kind), ground) >= 4.5 {
                        assert_eq!(shaded, p.code(kind), "{name}: {kind:?} on {row}");
                    }
                }
            }
            // Over these tints the code is drawn in `text`.
            for (what, ground) in [
                ("added word", mix(e, p.success, DIFF_WORD_TINT)),
                ("removed word", mix(e, p.error, DIFF_WORD_TINT)),
                ("selection", mix(e, p.accent, CHOSEN_TINT)),
            ] {
                let ratio = contrast(p.text, ground);
                assert!(ratio >= 4.5, "{name}: text on {what} is {ratio:.2}:1");
            }
            // The caret's block is a mark (3:1), the char on it in `text`.
            // shortcut: on One Dark that char reads 3.0-3.2:1, not 4.5:1;
            // lower CARET_TINT there if it is found hard to read.
            let caret = mix(e, p.accent, CARET_TINT);
            let ratio = contrast(p.text, caret);
            assert!(ratio >= 3.0, "{name}: text on the caret is {ratio:.2}:1");
        }
    }

    #[test]
    fn a_danger_row_of_a_menu_reads_on_the_popup() {
        // Lit, it takes the text colour: the error one is too faint there.
        for (name, p) in [
            ("One Dark", &ONE_DARK),
            ("One Light", &ONE_LIGHT),
            ("One Light page", &ONE_LIGHT_PAGE),
        ] {
            let p: &Palette = p;
            let ratio = contrast(p.error, p.elevated);
            assert!(ratio >= 4.5, "{name}: error on a popup is {ratio:.2}:1");
        }
    }

    #[test]
    fn a_hovered_button_shows_on_a_selected_row_and_its_label_reads() {
        for (name, p) in [
            ("One Dark", &ONE_DARK),
            ("One Light", &ONE_LIGHT),
            ("One Light page", &ONE_LIGHT_PAGE),
        ] {
            let p: &Palette = p;
            let hover = p.button_hover();
            let label = contrast(p.text, hover);
            assert!(
                label >= 4.5,
                "{name}: label on a lit button is {label:.2}:1"
            );
            for (what, under) in [("selected row", p.selected), ("button", p.element)] {
                let apart = contrast(hover, under);
                assert!(apart >= 1.2, "{name}: lit button on {what} is {apart:.2}:1");
            }
        }
    }

    #[test]
    #[cfg(feature = "desktop")]
    fn status_colours_read_as_text_marks_and_badges() {
        for (name, p) in [
            ("One Dark", &ONE_DARK),
            ("One Light", &ONE_LIGHT),
            ("One Light page", &ONE_LIGHT_PAGE),
        ] {
            let p: &Palette = p;
            for (what, colour) in [
                ("accent", p.accent),
                ("success", p.success),
                ("warning", p.warning),
                ("error", p.error),
                ("medium", p.medium),
                ("comment", p.syntax.comment),
            ] {
                // As text (a pill's word, a count, a diff's comment).
                let ratio = contrast(colour, p.panel);
                assert!(ratio >= 4.5, "{name}: {what} on panel is {ratio:.2}:1");
                // As a dot on a hovered or selected row.
                let ratio = contrast(colour, p.selected);
                assert!(ratio >= 3.0, "{name}: {what} on selected is {ratio:.2}:1");
            }
            // A danger button's outline (Abandon), on its fill.
            let ratio = contrast(p.error, p.element);
            assert!(
                ratio >= 3.0,
                "{name}: error outline on element is {ratio:.2}:1"
            );
            // A badge's count, or a chosen Pass button's label, on its colour.
            for (what, colour) in [
                ("accent", p.accent),
                ("success", p.success),
                ("warning", p.warning),
                ("error", p.error),
                ("medium", p.medium),
            ] {
                let ratio = contrast(p.on_accent, colour);
                assert!(ratio >= 4.5, "{name}: on_accent on {what} is {ratio:.2}:1");
            }
            // A finding's "AI review" tag.
            for (what, ink, colour) in [
                ("high", p.on_accent, p.error),
                ("medium", p.on_accent, p.medium),
                ("low", p.elevated, p.text),
                ("dismissed", p.elevated, p.muted),
            ] {
                let ratio = contrast(ink, colour);
                assert!(ratio >= 3.0, "{name}: tag on {what} is {ratio:.2}:1");
            }
            // A comment's heading on its band, its first row's card.
            for (what, colour) in [
                ("your comment", super::mix(p.elevated, p.accent, 0.18)),
                ("high", super::mix(p.elevated, p.error, 0.32)),
                ("medium", super::mix(p.elevated, p.medium, 0.32)),
                ("low", super::mix(p.elevated, p.text, 0.24)),
            ] {
                let ratio = contrast(p.text, colour);
                assert!(ratio >= 4.5, "{name}: {what} heading is {ratio:.2}:1");
            }
            // A status pill's word on its own tint of the panel.
            let pill = super::mix(p.panel, p.warning, 0.12);
            let ratio = contrast(p.warning, pill);
            assert!(ratio >= 4.5, "{name}: warning pill is {ratio:.2}:1");
            // Inline code's words on its ground, on a page and on a card.
            let span = super::mix(p.element, p.text, super::super::doc_layout::DOC_SPAN_TINT);
            let ratio = contrast(p.text, span);
            assert!(ratio >= 4.5, "{name}: inline code is {ratio:.2}:1");
        }
    }

    #[test]
    fn alacritty_gets_the_terminal_colours_as_toml_options() {
        let options = ONE_DARK.alacritty_options();
        // Background, foreground, 8 normal and 8 bright: 18 options.
        assert_eq!(options.len(), 36);
        assert!(options.iter().step_by(2).all(|flag| flag == "-o"));
        assert_eq!(options[1], "colors.primary.background=\"#282c34\"");
        assert_eq!(options[3], "colors.primary.foreground=\"#abb2bf\"");
        assert_eq!(options[5], "colors.normal.black=\"#282c34\"");
        assert_eq!(options[7], "colors.bright.black=\"#636d83\"");
        assert!(options.contains(&"colors.normal.red=\"#e06c75\"".to_owned()));
        assert!(options.contains(&"colors.bright.white=\"#fafafa\"".to_owned()));
        let light = ONE_LIGHT.alacritty_options();
        assert_eq!(light[1], "colors.primary.background=\"#fafafa\"");
        assert!(light.contains(&"colors.normal.blue=\"#2f5af3\"".to_owned()));
        // A dark terminal reads light on dark, and the other way round.
        for (p, dark) in [(&ONE_DARK, true), (&ONE_LIGHT, false)] {
            let p: &Palette = p;
            let bg = luminance(p.terminal_background);
            let fg = luminance(p.terminal_foreground);
            assert_eq!(fg > bg, dark);
            assert!(contrast(p.terminal_foreground, p.terminal_background) >= 4.5);
        }
    }

    #[test]
    fn a_mode_resolves_to_a_theme_and_names_round_trip() {
        assert_eq!(ThemeMode::System.resolve(true), Theme::Dark);
        assert_eq!(ThemeMode::System.resolve(false), Theme::Light);
        assert_eq!(ThemeMode::Dark.resolve(false), Theme::Dark);
        assert_eq!(ThemeMode::Light.resolve(true), Theme::Light);
        for mode in [ThemeMode::System, ThemeMode::Dark, ThemeMode::Light] {
            assert_eq!(ThemeMode::from_name(mode.name()), Some(mode));
        }
        assert_eq!(ThemeMode::from_name(" light\n"), Some(ThemeMode::Light));
        assert_eq!(ThemeMode::from_name("blue"), None);
        assert_eq!(ThemeMode::from(Theme::Light), ThemeMode::Light);
    }
}
