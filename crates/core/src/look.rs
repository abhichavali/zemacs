//! The look: everything about how the editor is drawn that is not a colour and
//! not a matter of taste about editing. How round a panel is, what its shadow is
//! like, how the cursor is shaped and how it travels, what the strip under a
//! window is made of.
//!
//! Its own struct, though each field is an ordinary row of
//! [`crate::settings::SETTINGS`], because these are what a *theme* may say
//! besides its colours: `(theme-look :corner-radius 0 :backdrop "scanlines")` in
//! a theme's file. The layering, by which a theme never overrides what a config
//! set and never leaves anything behind for the next theme, is Lisp's
//! (`%effective-setting` in `runtime/modes/modes.lisp`). What is here is the
//! values, and the renderer reads nothing else.
//!
//! Lengths are in points and not pixels, so that a radius or a gap is the same
//! size on a Retina display and on the one beside it. `Renderer::pt` turns them.

/// A closed list of words, and an enum of it: the shape of every setting whose
/// value is one of a few names.
macro_rules! words {
    ($(#[$doc:meta])* $name:ident { $($(#[$vdoc:meta])* $variant:ident = $word:literal),+ $(,)? }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name { $($(#[$vdoc])* $variant),+ }

        impl $name {
            pub const WORDS: &'static [&'static str] = &[$($word),+];

            pub fn name(self) -> &'static str {
                match self { $($name::$variant => $word),+ }
            }

            pub fn from_name(s: &str) -> Option<$name> {
                match s { $($word => Some($name::$variant),)+ _ => None }
            }
        }
    };
}

words! {
    /// What a floating panel casts.
    ShadowStyle {
        /// A blurred one, a little below the panel.
        Soft = "soft",
        /// A solid one, down and to the right: a sticker on a page.
        Hard = "hard",
        /// Light in the accent's colour, all the way round.
        Glow = "glow",
    }
}

words! {
    /// How much air there is around text, in the document and in the chrome.
    Density { Compact = "compact", Normal = "normal", Roomy = "roomy" }
}

words! {
    /// Whether the strip of open files is drawn at the top of a frame.
    TabBar {
        Always = "always",
        /// Once two files are open.
        Auto = "auto",
        Never = "never",
    }
}

words! {
    /// How the current tab is told from the others.
    TabStyle {
        /// In the page's own ground, so it runs on into the text below.
        Flat = "flat",
        /// A line of the accent under it.
        Underline = "underline",
        /// A rounded block that touches nothing.
        Pill = "pill",
        /// An outline round every one of them.
        Box = "box",
        /// The tab of a paper folder, rounded at the top.
        Folder = "folder",
    }
}

words! {
    /// What is round a panel, a button, a card.
    BorderStyle {
        /// A line of one colour.
        Line = "line",
        /// Lit along the top and the left and dark along the other two, as a button
        /// of Motif's is and a face of Emacs's with a `:box': it stands out of the
        /// page, and goes in when it is pressed.
        Bevel = "bevel",
    }
}

words! {
    /// What the strip at the foot of a window is.
    ModelineStyle {
        /// A bar of its own shade.
        Flat = "flat",
        /// The page's own ground, under a hairline.
        Line = "line",
        /// Lit along the top and dark along the bottom, as in Emacs and Motif.
        Bevel = "bevel",
        /// A bar whose two blocks end at a slant.
        Slant = "slant",
    }
}

words! {
    /// What has a modeline.
    ModelineScope {
        /// Every window, as in Emacs.
        Window = "window",
        /// The frame, for the window with the keyboard. Where there are several each
        /// has its name over it.
        Frame = "frame",
    }
}

words! {
    /// What the startup screen is.
    DashboardStyle {
        /// As in Emacs: every letter in its cell, and a plain bar for the chosen row.
        Text = "text",
        /// A panel of an application: the interface's font, keys on caps, rounded rows.
        Card = "card",
    }
}

words! {
    /// The cursor's shape in Normal state. Insert's is a bar whatever this says.
    CursorStyle {
        Block = "block",
        /// A block with its corners off.
        Soft = "soft",
        Bar = "bar",
        Underline = "underline",
        Outline = "outline",
    }
}

words! {
    CursorBlink {
        Steady = "steady",
        /// On and off, as a terminal's does.
        Blink = "blink",
        /// In and out.
        Fade = "fade",
    }
}

words! {
    /// How things come and go: panels, tabs, the cursor.
    Motion {
        /// At once.
        None = "none",
        Quick = "quick",
        Smooth = "smooth",
        /// A little too far, and back.
        Springy = "springy",
    }
}

words! {
    /// How the line the cursor is on is marked, where `highlight-line` is on.
    LineStyle {
        Fill = "fill",
        Outline = "outline",
        Underline = "underline",
        /// A bar at the edge of the window.
        Edge = "edge",
    }
}

words! {
    /// The lines down the indentation of code.
    IndentGuides { None = "none", Line = "line", Dots = "dots" }
}

words! {
    /// When a window's scroll bar is drawn.
    ScrollBar {
        /// While the view moves or the pointer is beside it, and then it fades.
        Auto = "auto",
        Always = "always",
        Never = "never",
    }
}

words! {
    /// What is behind the text.
    Backdrop {
        Plain = "plain",
        /// The rows of a cathode-ray tube.
        Scanlines = "scanlines",
        /// Darker at the foot, in squares of two colours and nothing between.
        Dither = "dither",
        /// The same in a newspaper's dots.
        Halftone = "halftone",
        /// The cells of a flat screen with few of them, as a pocket computer's.
        Pixels = "pixels",
        /// The grain of a sheet of paper.
        Paper = "paper",
        Grid = "grid",
        Dots = "dots",
        /// Lines of phosphor, and the beam going down them. This one moves and is
        /// drawn by the graphics card, as are the grain and the four at the end.
        Crt = "crt",
        /// The grain of a film.
        Grain = "grain",
        /// Lighter at the top than at the bottom.
        Gradient = "gradient",
        /// Darker towards the corners.
        Vignette = "vignette",
        /// The accent's light coming up from the bottom.
        Glow = "glow",
        /// The page's own colour, drifting a little.
        Haze = "haze",
        Stars = "stars",
        /// Curtains of the theme's colours.
        Aurora = "aurora",
        /// Light on the floor of a pool.
        Water = "water",
        /// Whatever `backdrop-paint` was given.
        Paint = "paint",
    }
}

impl Backdrop {
    /// For one the graphics card draws: its file in `runtime/shaders/`, and which of
    /// the others stands in for it where there is none.
    pub fn shader(self) -> Option<(&'static str, Backdrop)> {
        Some(match self {
            Backdrop::Aurora => ("aurora", Backdrop::Glow),
            Backdrop::Haze => ("haze", Backdrop::Gradient),
            Backdrop::Water => ("water", Backdrop::Vignette),
            Backdrop::Stars => ("stars", Backdrop::Vignette),
            Backdrop::Crt => ("crt", Backdrop::Scanlines),
            Backdrop::Grain => ("grain", Backdrop::Paper),
            _ => return None,
        })
    }
}

words! {
    /// What the editor's own words are set in: tabs, panels, the strip under a
    /// window. The text of a file is not among them.
    UiFace {
        /// The system's own, as its applications are.
        Sans = "sans",
        /// The one typeset pages are set in.
        Serif = "serif",
        /// The coding font, on its grid, as a terminal's program is.
        Mono = "mono",
    }
}

/// Which of the three faces a font file is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontRole {
    Body,
    Prose,
    Ui,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub radius: i32,
    pub border: i32,
    pub border_style: BorderStyle,
    pub shadow: i32,
    pub shadow_style: ShadowStyle,
    pub density: Density,
    pub pane_gap: i32,
    pub page_margin: i32,
    pub tab_bar: TabBar,
    pub tab_style: TabStyle,
    pub modeline: ModelineStyle,
    pub modeline_scope: ModelineScope,
    pub dashboard: DashboardStyle,
    pub cursor: CursorStyle,
    pub cursor_ms: u32,
    pub cursor_blink: CursorBlink,
    pub motion: Motion,
    pub line: LineStyle,
    pub guides: IndentGuides,
    pub scroll_bar: ScrollBar,
    pub backdrop: Backdrop,
    pub backdrop_strength: i32,
    /// What the glass of an old terminal does to all that is on it, in percent.
    pub scanlines: i32,
    pub phosphor: i32,
    pub curve: i32,
    pub vignette: i32,
    pub ui_face: UiFace,
    pub ui_size: i32,
    pub font_scale: i32,
}

/// What a theme that says nothing looks like, and an editor with no theme at all.
impl Default for Look {
    fn default() -> Self {
        Self {
            // Square, flat and in the coding font: an Emacs somebody has taken care of.
            // A theme turns any of it up.
            radius: 0,
            border: 1,
            border_style: BorderStyle::Line,
            shadow: 0,
            shadow_style: ShadowStyle::Soft,
            density: Density::Normal,
            pane_gap: 0,
            page_margin: 8,
            tab_bar: TabBar::Always,
            tab_style: TabStyle::Flat,
            modeline: ModelineStyle::Flat,
            modeline_scope: ModelineScope::Window,
            dashboard: DashboardStyle::Text,
            cursor: CursorStyle::Block,
            // Two or three frames: enough to be seen going, too short to be
            // waited for.
            cursor_ms: 60,
            cursor_blink: CursorBlink::Steady,
            motion: Motion::Smooth,
            line: LineStyle::Fill,
            // For the themes that want them: a page of code is quieter without.
            guides: IndentGuides::None,
            scroll_bar: ScrollBar::Auto,
            backdrop: Backdrop::Plain,
            backdrop_strength: 50,
            scanlines: 0,
            phosphor: 0,
            curve: 0,
            vignette: 0,
            ui_face: UiFace::Mono,
            ui_size: 84,
            font_scale: 100,
        }
    }
}

impl Look {
    /// `n` in the air this density gives it: three quarters, or five.
    pub fn air(&self, n: i32) -> i32 {
        match self.density {
            Density::Compact => n * 3 / 4,
            Density::Normal => n,
            Density::Roomy => n * 5 / 4,
        }
    }

    /// What the density adds to `line-spacing`, in its own percent. On top of
    /// the setting and not instead of it, so that a dense theme is denser than
    /// the others for somebody who likes all of them loose.
    pub fn leading(&self) -> i32 {
        match self.density {
            Density::Compact => -10,
            Density::Normal => 0,
            Density::Roomy => 15,
        }
    }
}
