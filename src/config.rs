//! Document configuration: columns, margins, per-element spanning.
//!
//! An `ikat.toml` sits next to the manuscript:
//!
//! ```toml
//! [document]
//! class = "IEEEtran"
//! class_options = ["conference"]
//! columns = 2
//! margins = "0.75in"
//!
//! [spans]
//! diagram = "wide"    # figure* — TikZ flowcharts breathe at text width
//! plot    = "column"  # figure  — data graphics stay in-column
//! table   = "column"
//! default = "column"
//! ```
//!
//! A single element overrides its kind default from Markdown with a
//! trailing attribute comment on the fence info line, e.g.
//! ```` ```mermaid {span=column} ````.

use serde::{Deserialize, Serialize};
use std::path::Path;

/// One/two-column placement of a floated element.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Span {
    /// Single column: `figure` / one-column table.
    Column,
    /// Full text width: `figure*`.
    Wide,
}

impl Span {
    pub fn latex_env(&self) -> &'static str {
        match self {
            Span::Column => "figure",
            Span::Wide => "figure*",
        }
    }

    pub fn latex_width(&self) -> &'static str {
        match self {
            Span::Column => "\\columnwidth",
            Span::Wide => "\\textwidth",
        }
    }
}

/// `[document]` table.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Document {
    #[serde(default = "default_class")]
    pub class: String,
    #[serde(default)]
    pub class_options: Vec<String>,
    #[serde(default = "default_columns")]
    pub columns: u8,
    #[serde(default = "default_margins")]
    pub margins: String,
}

fn default_class() -> String {
    "IEEEtran".to_string()
}
fn default_columns() -> u8 {
    2
}
fn default_margins() -> String {
    "0.75in".to_string()
}

impl Default for Document {
    fn default() -> Self {
        Self {
            class: default_class(),
            class_options: vec!["conference".to_string()],
            columns: default_columns(),
            margins: default_margins(),
        }
    }
}

/// Float placement for one element: how close to its manuscript
/// position LaTeX may keep it. `figure*` wide floats only support
/// Top/Bottom/Page/Barrier (LaTeX bans `[h]`/`[H]` on `*` floats).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Pos {
    /// `[t]`: top of column/page (default, journals-safe).
    Top,
    /// `[b]`: bottom (wide needs `dblfloatfix`, auto-added).
    Bottom,
    /// `[!tb]`: same column, top preferred, limits overridden.
    Both,
    /// `[p]`: dedicated float page.
    Page,
    /// `[h]`: here if it fits (polite request).
    Here,
    /// `[H]`: exactly here (needs `float` pkg, auto-added).
    Force,
    /// `\FloatBarrier` + `[t]`: never drift past this element.
    Barrier,
}

impl Pos {
    pub fn parse(s: &str) -> Result<Pos, String> {
        match s {
            "top" => Ok(Pos::Top),
            "bottom" => Ok(Pos::Bottom),
            "both" => Ok(Pos::Both),
            "page" => Ok(Pos::Page),
            "here" => Ok(Pos::Here),
            "force" => Ok(Pos::Force),
            "barrier" => Ok(Pos::Barrier),
            _ => Err(format!("pos must be {POS_NAMES}, got {s:?}")),
        }
    }

    /// LaTeX placement spec, or empty for Barrier (prefix instead).
    pub fn latex_spec(self) -> &'static str {
        match self {
            Pos::Top => "[t]",
            Pos::Bottom => "[b]",
            Pos::Both => "[!tb]",
            Pos::Page => "[p]",
            Pos::Here => "[h]",
            Pos::Force => "[H]",
            Pos::Barrier => "[t]",
        }
    }
}

/// The `pos` vocabulary in message order. Declared once: `Pos::parse`
/// and the attribute parser's errors both read it (stage R1 merged
/// the two implementations).
pub const POS_NAMES: &str = "top|bottom|both|page|here|force|barrier";

/// Caption placement: figures conventionally below, tables above.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CaptionPos {
    Top,
    Bottom,
}

/// The `captionpos` vocabulary in message order (see [`POS_NAMES`]).
pub const CAPTIONPOS_NAMES: &str = "top|bottom";

impl CaptionPos {
    pub fn parse(s: &str) -> Result<CaptionPos, String> {
        match s {
            "top" => Ok(CaptionPos::Top),
            "bottom" => Ok(CaptionPos::Bottom),
            _ => Err(format!("captionpos must be {CAPTIONPOS_NAMES}, got {s:?}")),
        }
    }
}

/// Package needs one float element can trigger, OR-combined across
/// the document. The preamble (or template validation) consumes this.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FloatNeeds {
    pub float_h: bool,
    pub barrier: bool,
    pub dblfloat: bool,
    pub graphicx: bool,
    pub rotating: bool,
    /// A display-math span wider than the column takes a full-width
    /// `strip` (M7.8) — needs the cuted package.
    pub strip: bool,
    /// A table that fits no upright span takes a real landscape page
    /// (`pdflscape`'s `landscape` environment) — needs `pdflscape`.
    pub landscape: bool,
}

impl FloatNeeds {
    pub fn none() -> Self {
        Self::default()
    }

    pub fn add(&mut self, o: FloatNeeds) {
        self.float_h |= o.float_h;
        self.barrier |= o.barrier;
        self.dblfloat |= o.dblfloat;
        self.graphicx |= o.graphicx;
        self.rotating |= o.rotating;
        self.strip |= o.strip;
        self.landscape |= o.landscape;
    }

    /// Preamble lines, in load order.
    pub fn packages(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.float_h {
            out.push("\\usepackage{float}".to_string());
        }
        if self.barrier {
            out.push("\\usepackage{placeins}".to_string());
        }
        if self.dblfloat {
            out.push("\\usepackage{dblfloatfix}".to_string());
        }
        if self.rotating {
            out.push("\\usepackage{rotating}".to_string());
        }
        if self.strip {
            out.push("\\usepackage{cuted}".to_string());
        }
        if self.landscape {
            out.push(crate::texenv::LANDSCAPE_PREAMBLE.to_string());
        }
        out
    }

    /// LaTeX names template validation requires in the head.
    pub fn required_names(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.float_h {
            out.push("float");
        }
        if self.barrier {
            out.push("placeins");
        }
        if self.dblfloat {
            out.push("dblfloatfix");
        }
        if self.rotating {
            out.push("rotating");
        }
        if self.strip {
            out.push("cuted");
        }
        if self.graphicx {
            out.push("graphicx");
        }
        if self.landscape {
            // The landscape environment; pdflscape or lscape both provide it.
            out.push("lscape");
        }
        out
    }
}

/// `[spans]` table: default float span per element kind.
/// `picture` (precompiled graphics) falls back to `diagram` when
/// unset, so existing documents keep their wide figures.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Spans {
    #[serde(default = "span_wide")]
    pub diagram: Span,
    #[serde(default = "span_column")]
    pub plot: Span,
    #[serde(default = "span_column")]
    pub table: Span,
    #[serde(default)]
    pub picture: Option<Span>,
    #[serde(default = "span_column")]
    pub default: Span,
}

fn span_wide() -> Span {
    Span::Wide
}
fn span_column() -> Span {
    Span::Column
}

impl Default for Spans {
    fn default() -> Self {
        Self {
            diagram: Span::Wide,
            plot: Span::Column,
            table: Span::Column,
            picture: None,
            default: Span::Column,
        }
    }
}

impl Spans {
    pub fn for_kind(&self, kind: &str) -> Span {
        match kind {
            "diagram" => self.diagram,
            "plot" => self.plot,
            "table" => self.table,
            "picture" => self.picture.unwrap_or(self.diagram),
            _ => self.default,
        }
    }
}

/// `[template]` table: user-supplied preamble pieces.
///
/// ```toml
/// [template]
/// preamble_file = "journal-head.tex"  # replaces the generated head
/// preamble_append = ["\\usepackage{natbib}"]  # extra lines before \\begin{document}
/// ```
///
/// `preamble_file` is resolved by Python relative to the toml file;
/// Rust only ever sees file *content* (via `BuildSpec`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Template {
    #[serde(default)]
    pub preamble_file: String,
    #[serde(default)]
    pub preamble_append: Vec<String>,
    /// Top-matter classes (ACM, Elsevier, APS) set the abstract in
    /// `\maketitle`: hoist the body's abstract env before it.
    #[serde(default)]
    pub abstract_before_maketitle: bool,
    /// Whole-document skeleton file (level 3 escape hatch);
    /// mutually exclusive with `preamble_file` (checked at build).
    #[serde(default)]
    pub skeleton: String,
}

/// `[typography]` table: text-flow guards. Three shipped defects,
/// three guards — all of them invisible in a default weave but
/// visible the moment a column has to absorb slack:
///
/// * **No void under a heading.** A two-column class forces
///   `\flushbottom`, so vertical justification stretches *every*
///   rubber skip in the column — and when the column is short by more
///   than the available stretch, the ratio is unbounded: the
///   `\@startsection` afterskip (2.3ex plus .2ex) turned into a 50pt
///   void under a heading. `\raggedbottom` (in an `\AtBeginDocument`
///   hook, after the class has issued its own) removes the demand:
///   columns end where their text ends.
/// * **No stranded first/last line.** `\widowpenalty` and
///   `\clubpenalty` are set in the same hook (classes reset them at
///   load: IEEEtran ships 1000, article 150) *and* `\@clubpenalty`
///   is pinned — LaTeX's `\@afterheading` restores `\clubpenalty`
///   from `\@clubpenalty` after the first paragraph of every
///   section, which would otherwise undo the guard exactly where a
///   stranding is most likely.
/// * **Space after an in-text float.** `\intextsep` is pinned to
///   one baseline with no shrink, so a `[h]`/`[H]` figure or table
///   is separated from the text that follows by the same gap in
///   every class (article 12pt±2, IEEEtran 0.85\baselineskip±0.2).
/// * **No stretched headings.** A justified heading in a narrow
///   column spreads its words across the measure ("Appendix:
///   skeleton    token"); `\@hangfrom` is patched to set the heading
///   ragged right wherever the class's own style left it justified.
///   Centred headings (IEEEtran) and indented ones keep their style.
///
/// Default ON: these are bugfixes, not style choices.
///
/// ```toml
/// [typography]
/// keep_with_next = true  # flow guards: penalties + keep-with-next
/// min_lines = 2          # body lines required after a heading
/// ragged_bottom = true   # \raggedbottom: no stretch voids
/// ```
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Typography {
    #[serde(default = "keep_true")]
    pub keep_with_next: bool,
    #[serde(default = "min_two")]
    pub min_lines: i64,
    /// Emit `\raggedbottom` with the guards. Off restores the
    /// class's flush-bottom justification (journals that insist on
    /// aligned columns) at the cost of the stretch voids this guard
    /// exists to remove.
    #[serde(default = "keep_true")]
    pub ragged_bottom: bool,
}

fn keep_true() -> bool {
    true
}
fn min_two() -> i64 {
    2
}

impl Default for Typography {
    fn default() -> Self {
        Self { keep_with_next: true, min_lines: 2, ragged_bottom: true }
    }
}

impl Typography {
    /// Guard lines for knobs that differ from LaTeX defaults.
    /// LaTeX ships club/widow penalties at 150 and no heading
    /// guards, so a default `[typography]` EMITS lines (unlike
    /// `[floats]`, whose defaults match LaTeX). Turning the guards
    /// off emits nothing — free breaks are already the default.
    ///
    /// The `\AtBeginDocument` hook is load-bearing: classes set
    /// these knobs at load time, and `\document` itself copies
    /// `\clubpenalty` into `\@clubpenalty` before the body runs.
    pub fn setup_lines(&self) -> Vec<String> {
        if !self.keep_with_next {
            return Vec::new();
        }
        let mut hook = String::from(
            "\\AtBeginDocument{\\clubpenalty=\\@M\\widowpenalty=\\@M\
             \\displaywidowpenalty=\\@M\\@clubpenalty=\\@M",
        );
        if self.ragged_bottom {
            hook.push_str("\\raggedbottom");
        }
        // One baseline, no shrink: the gap cannot collapse under
        // vertical justification, and it is class-independent.
        hook.push_str("\\setlength{\\intextsep}{1\\baselineskip\\@plus.25\\baselineskip\\@minus\\z@}");
        hook.push('}');
        let mut lines = vec![
            "\\makeatletter".to_string(),
            format!("{KEEP_COMMAND}{BODY}"),
            hook,
        ];
        lines.extend(heading_guard_lines());
        lines.push("\\makeatother".to_string());
        lines
    }

    /// Keep-with-next reservation before a heading: the heading plus
    /// `min_lines` of body must fit, else the break comes first.
    ///
    /// `\ikatkeep` measures `\pagegoal-\pagetotal` and forces the
    /// break (`\penalty-\@M`) when the reservation does not fit. The
    /// needspace package's polite `\penalty-100` bidding is not
    /// enough under `\raggedbottom` (every free break costs the same
    /// 0), and its reservation glue is rubber — the exact skip that
    /// vertical justification blows up into a void. Measuring leaves
    /// no glue behind.
    pub fn keep_line(&self) -> String {
        format!("\\ikatkeep{{{}\\baselineskip}}", self.min_lines + 1)
    }
}

/// The `\ikatkeep` definition, minus its name. One line: it rides a
/// generated preamble and must read as a unit in a `.tex` diff. No
/// `%` anywhere — a comment would eat the rest of the line, closing
/// brace included.
const BODY: &str = r"{\par\begingroup\setlength{\dimen@}{#1}\dimen@ii\pagegoal\advance\dimen@ii-\pagetotal\ifdim\dimen@>\dimen@ii \ifdim\dimen@ii>\z@ \vfil\fi \penalty-\@M \fi\endgroup}";
const KEEP_COMMAND: &str = "\\providecommand\\ikatkeep[1]";

/// Ragged-right section headings, wherever the class justifies them.
///
/// A justified heading in a narrow column spreads its words apart — the
/// showcase's "6 Appendix: skeleton token contract" carried inter-word
/// glue of -1561/1000 em, four to six times a normal space. `\@hangfrom`
/// is the kernel hook `\@sect`/`\@ssect` call once per heading and it
/// runs *after* the class's style hook, so `\leftskip` still shows what
/// that style asked for: a centred heading (IEEEtran's `\centering`)
/// has fil stretch there and is left alone, as is an indented one. Only
/// a plain flush-left justified heading gets `\raggedright` — and with
/// a fil `\rightskip` no short line costs badness, so TeX never picks a
/// hyphenated break either.
///
/// Preamble-level, not `\AtBeginDocument`: a parameterized `\def`
/// inside a hook argument needs doubled parameter signs, and the four
/// shipped classes that use the kernel hook never redefine it at
/// begin-document.
fn heading_guard_lines() -> [String; 3] {
    [
        "\\let\\ikat@hangfrom\\@hangfrom".to_string(),
        "\\def\\@hangfrom#1{\\ikat@hangfrom{#1}\\ikat@headstyle}".to_string(),
        "\\def\\ikat@headstyle{\\ifnum\\gluestretchorder\\leftskip>\\z@\\else\
         \\ifdim\\leftskip>\\z@\\else\\raggedright\\fi\\fi}"
            .to_string(),
    ]
}

/// `[floats]` table: document-wide float tuning. Fraction/counter
/// lines are emitted into the preamble ONLY when they differ from
/// the LaTeX defaults, so default documents weave byte-identically.
///
/// ```toml
/// [floats]
/// pos_default = "top"
/// topfraction = 0.9
/// bottomfraction = 0.8
/// textfraction = 0.1
/// floatpagefraction = 0.6
/// topnumber = 2
/// bottomnumber = 2
/// barrier_sections = false
/// barrier_before_refs = false
/// ```
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Floats {
    #[serde(default = "pos_top")]
    pub pos_default: Pos,
    #[serde(default = "frac_top")]
    pub topfraction: f64,
    #[serde(default = "frac_bottom")]
    pub bottomfraction: f64,
    #[serde(default = "frac_text")]
    pub textfraction: f64,
    #[serde(default = "frac_floatpage")]
    pub floatpagefraction: f64,
    #[serde(default = "num_top")]
    pub topnumber: i64,
    #[serde(default = "num_bottom")]
    pub bottomnumber: i64,
    #[serde(default)]
    pub barrier_sections: bool,
    /// `\FloatBarrier` before `\bibliography`: pending floats flush
    /// at the body end instead of spilling into/past the reference
    /// list (bio-medsea's Figs 7-14 landed after `References` without
    /// it). Off by default: it appends one line to the document, so
    /// default weaves stay byte-identical.
    #[serde(default)]
    pub barrier_before_refs: bool,
    /// Height cap for picture-mode (external-graphic) figures:
    /// `[width=W,height=H,keepaspectratio]`, so tall standalone PDFs
    /// scale instead of clipping off the page. TeX length.
    #[serde(default = "floats_max_height")]
    pub figure_max_height: String,
}

fn floats_max_height() -> String {
    "0.85\\textheight".to_string()
}
fn pos_top() -> Pos {
    Pos::Top
}
fn frac_top() -> f64 {
    0.7
}
fn frac_bottom() -> f64 {
    0.3
}
fn frac_text() -> f64 {
    0.2
}
fn frac_floatpage() -> f64 {
    0.5
}
fn num_top() -> i64 {
    2
}
fn num_bottom() -> i64 {
    1
}

impl Default for Floats {
    fn default() -> Self {
        Self {
            pos_default: Pos::Top,
            topfraction: 0.7,
            bottomfraction: 0.3,
            textfraction: 0.2,
            floatpagefraction: 0.5,
            topnumber: 2,
            bottomnumber: 1,
            barrier_sections: false,
            barrier_before_refs: false,
            figure_max_height: floats_max_height(),
        }
    }
}

impl Floats {
    /// Preamble lines for knobs that differ from LaTeX defaults.
    /// Empty for a default `[floats]` (golden parity).
    pub fn setup_lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        let mut frac = |name: &str, val: f64, dflt: f64| {
            if (val - dflt).abs() > 1e-9 {
                lines.push(format!("\\renewcommand{{\\{name}}}{{{val}}}"));
            }
        };
        frac("topfraction", self.topfraction, 0.7);
        frac("bottomfraction", self.bottomfraction, 0.3);
        frac("textfraction", self.textfraction, 0.2);
        frac("floatpagefraction", self.floatpagefraction, 0.5);
        if self.topnumber != 2 {
            lines.push(format!("\\setcounter{{topnumber}}{{{}}}", self.topnumber));
        }
        if self.bottomnumber != 1 {
            lines.push(format!("\\setcounter{{bottomnumber}}{{{}}}", self.bottomnumber));
        }
        lines
    }
}

/// `[layout]` table: auto-layout policy knobs consumed by
/// `ikat layout` (see `crate::autolayout`). Input-only — nothing
/// here is emitted into TeX, so absent means defaults and the
/// golden paper is untouched.
///
/// ```toml
/// [layout]
/// textheight_cm = 23.0
/// column_cm = 8.9
/// textwidth_cm = 17.8
/// caption_cm = 1.0
/// here_max_cm = 7.0
/// page_frac = 0.6
/// min_width = 0.4
/// wide_ratio = 1.25
/// lead_bonus_cm = 1.0
/// late_wide_lines = 15
/// top_frac = 0.7
/// tail_lines = 6
/// auto_adapt = true
/// ```
///
/// `column_cm`, `textwidth_cm` and `textheight_cm` are the *effective*
/// geometry every fit decision measures against — advisor and weaver
/// alike, one number each. They are derived from the document
/// (columns, class/head, `[document] margins`) when the keys are
/// absent; an explicit key always wins over the derivation
/// (`Config::from_toml` does it, `derive_geometry` below).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LayoutPolicy {
    /// Usable column height, derived from the class/head.
    #[serde(default = "layout_textheight")]
    pub textheight_cm: f64,
    /// Single-column width, derived from the class/head. In a
    /// one-column document this equals `textwidth_cm`.
    #[serde(default = "layout_column")]
    pub column_cm: f64,
    /// Full text width, derived from the class/head.
    #[serde(default = "layout_textwidth")]
    pub textwidth_cm: f64,
    /// Text columns of the document (`[document] columns`), filled by
    /// the derivation: a one-column document has no wide span at all
    /// (`\textwidth == \columnwidth`), so `figure*`/`table*` must
    /// never be suggested or emitted. Not an input key.
    #[serde(skip)]
    pub columns: u8,
    /// Caption allowance added to content height in fit tests.
    #[serde(default = "layout_caption")]
    pub caption_cm: f64,
    /// Tallest float (content + caption) that may sit in-flow (calibrated: the showcase sits a 6.8cm float in-flow).
    #[serde(default = "layout_here_max")]
    pub here_max_cm: f64,
    /// Content taller than this fraction of the text height is a
    /// dedicated-page float even before shrinking is tried.
    #[serde(default = "layout_page_frac")]
    pub page_frac: f64,
    /// Narrowest `width=` the shrinker may emit. Diagrams scale their
    /// node text with the coordinates (`transform shape`), so this is
    /// the legibility floor for the *scaled* text, not a label-crowding
    /// limit. Below it the diagram takes a wide span (or a page) instead.
    #[serde(default = "layout_min_width")]
    pub min_width: f64,
    /// Tables wider than this multiple of the column go `wide`.
    /// X-columns wrap, so a table slightly over the column still
    /// sets fine — only clearly wider ones earn full width.
    #[serde(default = "layout_wide_ratio")]
    pub wide_ratio: f64,
    /// A `wide` float with fewer body prose lines remaining than
    /// this takes a dedicated `page` instead of `top`: no downstream
    /// tops are left, so it would pile at the document end — or meet
    /// a `\FloatBarrier` still pending and eject the column (the
    /// placeins eject leaves a half-empty column behind). Float pages
    /// never strand columns: text flows past them. Skipped in
    /// prose-free manuscripts (B1 stubs carry no discussing text, so
    /// there is no adjacency to protect and their pins stay exact).
    #[serde(default = "layout_tail_lines")]
    pub tail_lines: usize,
    /// A `wide` float declared more prose lines than this after
    /// the section start (or the previous float) earns a move-the-
    /// fence note: page-top floats declared late strand trailing
    /// pages (showcase Table 4 lived alone on p8 until its fence
    /// moved above the prose).
    #[serde(default = "layout_late_wide")]
    pub late_wide_lines: usize,
    /// Extra in-flow budget (cm) for a section's lead diagram.
    /// Section starts land near fresh columns, so the first float
    /// has the best room odds; later floats face consumed columns.
    #[serde(default = "layout_lead_bonus")]
    pub lead_bonus_cm: f64,
    /// Page-top budget: a `wide` float taller than this fraction
    /// of the text height cannot take a page top (LaTeX `topfraction`
    /// / `dbltopfraction`, both 0.7 by default) — `[t]` would refuse
    /// it and the queue behind it strands toward the document end
    /// (psych-maia's 41-row table piled on p25 until this rule
    /// sent it to a dedicated page instead).
    #[serde(default = "layout_top_frac")]
    pub top_frac: f64,
    /// Master kill-switch for weave-time figure auto-adaptation
    /// (span/pos/width from measured geometry, picture height cap,
    /// cluster-fit expansion). Default true: explicit fence attrs
    /// always win, and every applied adaptation reports into
    /// `BuildResult.notes` (stderr on the CLI). False restores
    /// hand-only behavior.
    #[serde(default = "layout_auto_adapt")]
    pub auto_adapt: bool,
}

fn layout_textheight() -> f64 {
    23.0
}
fn layout_column() -> f64 {
    8.9
}
fn layout_textwidth() -> f64 {
    17.8
}
fn layout_caption() -> f64 {
    1.0
}
fn layout_here_max() -> f64 {
    7.0
}
fn layout_page_frac() -> f64 {
    0.6
}
fn layout_min_width() -> f64 {
    0.4
}
fn layout_wide_ratio() -> f64 {
    1.25
}
fn layout_lead_bonus() -> f64 {
    1.0
}
fn layout_late_wide() -> usize {
    15
}
fn layout_tail_lines() -> usize {
    // A top float needs about a column of downstream text to anchor
    // against (~6 paragraphs); less takes a dedicated page. (Was 10
    // prose *lines* under JATS-newline counting — the paragraph unit
    // made that three times stricter than calibrated.)
    6
}
fn layout_top_frac() -> f64 {
    0.7
}
fn layout_auto_adapt() -> bool {
    true
}

impl Default for LayoutPolicy {
    fn default() -> Self {
        Self {
            textheight_cm: layout_textheight(),
            column_cm: layout_column(),
            textwidth_cm: layout_textwidth(),
            columns: 2,
            caption_cm: layout_caption(),
            here_max_cm: layout_here_max(),
            page_frac: layout_page_frac(),
            min_width: layout_min_width(),
            wide_ratio: layout_wide_ratio(),
            lead_bonus_cm: layout_lead_bonus(),
            late_wide_lines: layout_late_wide(),
            top_frac: layout_top_frac(),
            tail_lines: layout_tail_lines(),
            auto_adapt: layout_auto_adapt(),
        }
    }
}

/// Effective page geometry, cm: what every fit decision measures
/// against. Reads the (derived or explicit) numbers off the policy, so
/// tables and diagrams share one source (`Config::geometry`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Geometry {
    /// Text columns of the document.
    pub columns: u8,
    /// One column.
    pub column_cm: f64,
    /// Full measure (`\textwidth`).
    pub textwidth_cm: f64,
    /// Full height (`\textheight`).
    pub textheight_cm: f64,
}

impl LayoutPolicy {
    /// The effective geometry this policy measures against.
    pub fn geometry(&self) -> Geometry {
        Geometry {
            columns: self.columns.max(1),
            column_cm: self.column_cm,
            textwidth_cm: self.textwidth_cm,
            textheight_cm: self.textheight_cm,
        }
    }
}

impl Geometry {
    /// Can this document emit a wide float at all? One column means
    /// `\textwidth == \columnwidth`: `figure*`/`table*` would span the
    /// same width as a plain `figure` (and `article` in one-column mode
    /// only accepts them at a page top), so they are never suggested.
    pub fn has_wide(&self) -> bool {
        self.columns > 1 && self.textwidth_cm > self.column_cm + 0.1
    }
}

/// Probe-measured geometry of the shipped heads and of the generated
/// preamble: `(key, columns, textwidth_cm, columnwidth_cm, textheight_cm)`.
///
/// Calibration probe (TeX Live, Letter paper), measured *in the body* —
/// LaTeX sets `\columnwidth=\textwidth` at `\begin{document}`, so a
/// preamble probe reports the class default instead:
///
/// ```text
/// \typeout{\the\textwidth} \typeout{\the\columnwidth} \typeout{\the\textheight}
/// ```
///
/// | key                  | textwidth      | columnwidth  | textheight     |
/// |----------------------|----------------|--------------|----------------|
/// | `article-1col` head  | 469.76pt 16.51 | 469.76 16.51 | 650.43pt 22.86 |
/// | `article-2col` head  | 505.89pt 17.78 | 247.94  8.71 | 686.56pt 24.13 |
/// | `article-3col` head  | 527.57pt 18.54 | 169.19  5.95 | 708.25pt 24.89 |
/// | `arxiv` head         | 360.00pt 12.65 | 360.00 12.65 | 541.40pt 19.03 |
/// | `ieee-conference`    | 516.00pt 18.14 | 252.00  8.86 | 672.00pt 23.62 |
/// | `acm-sigconf`        | 506.30pt 17.79 | 241.15  8.48 | 626.00pt 22.00 |
/// | `aps`                | 510.00pt 17.92 | 246.00  8.65 | 672.00pt 23.62 |
/// | `elsevier`           | 390.00pt 13.71 | 390.00 13.71 | 548.50pt 19.28 |
/// | `springer-llncs`     | 347.12pt 12.20 | 347.12 12.20 | 549.14pt 19.30 |
/// | generated `article`  | 360.00pt 12.65 | 360.00 12.65 | 541.40pt 19.03 |
/// | generated `article`  | 469.00pt 16.48 | 229.50  8.07 | 541.40pt 19.03 |
/// |  (`twocolumn`)       |                |              |                |
/// | generated `IEEEtran` | 516.00pt 18.14 | 252.00  8.86 | 672.00pt 23.62 |
///
/// The two IEEEtran two-column rows store the calibrated policy
/// numbers instead (see the comment on the constant); everything else
/// is the probe verbatim.
///
/// The generated preamble (`ikat build` without a template) sets no
/// geometry package, so it inherits the class default — a plain
/// `article` is 12.65cm wide, not the 16.5cm of the `article-1col`
/// head. `columns` distinguishes the two `article` rows.
const PROBED_GEOMETRY: &[(&str, u8, f64, f64, f64)] = &[
    ("article-1col", 1, 16.51, 16.51, 22.86),
    ("article-2col", 2, 17.78, 8.71, 24.13),
    ("article-3col", 3, 18.54, 5.95, 24.89),
    ("arxiv", 1, 12.65, 12.65, 19.03),
    // The two IEEEtran two-column shapes keep the *calibrated policy*
    // values (17.8 / 8.9 / 23.0), not the probe numbers: the frozen
    // IEEEtran track (the showcase paper, `examples/headproof`) is
    // calibrated against them and they sit inside the estimator's own
    // 2% headroom of the probe (I-02 is about documents measured
    // against a page they do not have, not about 0.3cm).
    ("ieee-conference", 2, 17.80, 8.90, 23.00),
    ("acm-sigconf", 2, 17.79, 8.48, 22.00),
    ("aps", 2, 17.92, 8.65, 23.62),
    ("elsevier", 1, 13.71, 13.71, 19.28),
    ("springer-llncs", 1, 12.20, 12.20, 19.30),
    ("article", 1, 12.65, 12.65, 19.03),
    ("article", 2, 16.48, 8.07, 19.03),
    ("IEEEtran", 2, 17.80, 8.90, 23.00),
    ("acmart", 2, 17.79, 8.48, 22.00),
    ("revtex4-2", 2, 17.92, 8.65, 23.62),
    ("elsarticle", 1, 13.71, 13.71, 19.28),
    ("llncs", 1, 12.20, 12.20, 19.30),
];

/// The `PROBED_GEOMETRY` row for `key` with `columns` columns. A row
/// measured in a multi-column shape answers a one-column request too:
/// the wide measure and the height stay, and the one-column rule
/// (`columnwidth == textwidth`) applies.
fn probed_geometry(key: &str, columns: u8) -> Option<(f64, f64, f64)> {
    let exact = PROBED_GEOMETRY
        .iter()
        .find(|(k, c, ..)| *k == key && *c == columns.max(1));
    let row = exact.or_else(|| {
        if columns <= 1 {
            PROBED_GEOMETRY.iter().find(|(k, ..)| *k == key)
        } else {
            None
        }
    })?;
    let (_, _, textwidth, column, textheight) = *row;
    if columns <= 1 {
        // One-column modes set \columnwidth=\textwidth.
        Some((textwidth, textwidth, textheight))
    } else {
        Some((textwidth, column, textheight))
    }
}

/// Paper size the margin estimate assumes (Letter, 8.5x11in).
const PAPER_W_CM: f64 = 21.59;
const PAPER_H_CM: f64 = 27.94;
/// `\columnsep` of the `article` family (10pt), for an unknown class.
const ASSUMED_COLUMNSEP_CM: f64 = 0.35;

/// `[document] margins` in cm: a bare number is cm, a TeX dimension
/// (`0.75in`, `2cm`, `54pt`, `6pc`) is converted. `None` when the
/// string is not a dimension.
pub fn margins_cm(raw: &str) -> Option<f64> {
    let s = raw.trim();
    let digits: String = s.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    if digits.is_empty() {
        return None;
    }
    let value: f64 = digits.parse().ok()?;
    let unit = s[digits.len()..].trim();
    let cm = match unit {
        "" | "cm" => value,
        "mm" => value / 10.0,
        "in" => value * 2.54,
        "pt" => value * 2.54 / 72.27,
        "bp" => value * 2.54 / 72.0,
        "pc" => value * 12.0 * 2.54 / 72.27,
        _ => return None,
    };
    if cm > 0.0 {
        Some(cm)
    } else {
        None
    }
}

impl Config {
    pub fn from_toml(src: &str) -> Result<Self, String> {
        let mut cfg: Config = toml::from_str(src).map_err(|e| format!("ikat.toml: {e}"))?;
        cfg.derive_geometry(src);
        Ok(cfg)
    }

    /// The effective geometry every fit decision measures against.
    pub fn geometry(&self) -> Geometry {
        self.layout.geometry()
    }

    /// Fill the `[layout]` geometry from the document (I-02): the
    /// class/template owns the text width, not the IEEE calibration.
    /// An explicit `[layout]` key always wins (principle 2).
    fn derive_geometry(&mut self, toml_src: &str) {
        let columns = self.document.columns.max(1);
        self.layout.columns = columns;
        let explicit = explicit_geometry_keys(toml_src);
        let derived = self
            .probed_key()
            .and_then(|key| probed_geometry(&key, columns))
            .or_else(|| self.margin_estimate(columns));
        let Some((textwidth, column, textheight)) = derived else {
            // Unknown head and no usable margins: keep the calibrated
            // defaults rather than guess (a float that works today
            // stays untouched).
            return;
        };
        // One column: `\textwidth == \columnwidth`, no wide span.
        let column = if columns <= 1 { textwidth } else { column };
        if !explicit.0 {
            self.layout.column_cm = round2(column);
        }
        if !explicit.1 {
            self.layout.textwidth_cm = round2(textwidth);
        }
        if !explicit.2 {
            self.layout.textheight_cm = round2(textheight);
        }
    }

    /// The `PROBED_GEOMETRY` key that describes the emitted preamble:
    /// the template head's name when one is set (`article-1col`,
    /// `ieee-conference`, ...), else the document class (the generated
    /// preamble is `\documentclass[opts]{class}` and adds no geometry).
    fn probed_key(&self) -> Option<String> {
        if !self.template.preamble_file.is_empty() {
            let stem = Path::new(&self.template.preamble_file)
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())?;
            let name = stem.strip_suffix("-head").unwrap_or(&stem).to_string();
            if PROBED_GEOMETRY.iter().any(|(k, ..)| *k == name) {
                return Some(name);
            }
        }
        // A head library or a skeleton we did not probe still sets its
        // geometry through the class (`\documentclass` is the page).
        Some(self.document.class.clone())
    }

    /// Fallback for a head we did not probe: Letter paper minus the
    /// `[document] margins` (`[template] preamble_file` libraries that
    /// use `{{{margins}}}`). `None` when the margins do not parse.
    fn margin_estimate(&self, columns: u8) -> Option<(f64, f64, f64)> {
        let m = margins_cm(&self.document.margins)?;
        let textwidth = PAPER_W_CM - 2.0 * m;
        let textheight = PAPER_H_CM - 2.0 * m;
        if textwidth < 5.0 {
            return None;
        }
        let column = if columns <= 1 {
            textwidth
        } else {
            (textwidth - ASSUMED_COLUMNSEP_CM * (columns as f64 - 1.0)) / columns as f64
        };
        Some((textwidth, column, textheight))
    }
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// Which `[layout]` geometry keys the TOML set explicitly, as
/// `(column_cm, textwidth_cm, textheight_cm)`.
fn explicit_geometry_keys(toml_src: &str) -> (bool, bool, bool) {
    let Ok(value) = toml::from_str::<toml::Value>(toml_src) else {
        return (false, false, false);
    };
    let Some(layout) = value.get("layout").and_then(|v| v.as_table()) else {
        return (false, false, false);
    };
    (
        layout.contains_key("column_cm"),
        layout.contains_key("textwidth_cm"),
        layout.contains_key("textheight_cm"),
    )
}

/// `[tables]` policy: how far a table may go to fit.
///
/// ```toml
/// [tables]
/// compact_tables = false
/// landscape = true
/// span_steps = true
/// arraystretch = 1.12
/// ```
///
/// The fit order is fixed (the column, wider spans, a landscape page,
/// a split); the knobs only allow or forbid rungs.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tables {
    /// Run the width/height ladder even when no cell overflows:
    /// `Compact` shrinks to `\footnotesize`, `Tiny` to `\scriptsize`
    /// (both upright). Off by default: auto-changing fonts is a
    /// manuscript-level policy choice, and the frozen paper track
    /// (58 accepted mild overfulls) must weave byte-identically.
    /// The auto-layout notes always measure the ladder and name the
    /// fix either way.
    #[serde(default)]
    pub compact_tables: bool,
    /// A table no upright span can hold takes a dedicated landscape
    /// page (`pdflscape`) instead of a rotated `sidewaystable`. On
    /// by default — a landscape page reads correctly in a viewer,
    /// a rotated float does not. Off forbids the rung: the table
    /// goes straight to the split across pages.
    #[serde(default = "tables_true")]
    pub landscape: bool,
    /// Step through multi-column spans (`\dimexpr2\columnwidth+
    /// \columnsep`, ...) before the full text width, so a 3-column
    /// template spends two columns when two suffice. Off jumps from
    /// one column straight to `\textwidth` (the pre-0.13.7 shape).
    #[serde(default = "tables_true")]
    pub span_steps: bool,
    /// Row stretch inside tables (`\arraystretch`): 1.0 is LaTeX's
    /// cramped default, 1.12 opens the rows without turning airy.
    /// The height model scales with it, so a roomier table promotes
    /// or splits at the same real height.
    #[serde(default = "tables_arraystretch")]
    pub arraystretch: f64,
}

fn tables_true() -> bool {
    true
}
fn tables_arraystretch() -> f64 {
    crate::table::ARRAY_STRETCH
}

impl Default for Tables {
    fn default() -> Self {
        Self {
            compact_tables: false,
            landscape: tables_true(),
            span_steps: tables_true(),
            arraystretch: tables_arraystretch(),
        }
    }
}

/// Whole-file configuration.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub document: Document,
    #[serde(default)]
    pub spans: Spans,
    #[serde(default)]
    pub tables: Tables,
    #[serde(default)]
    pub floats: Floats,
    #[serde(default)]
    pub typography: Typography,
    #[serde(default)]
    pub template: Template,
    #[serde(default)]
    pub layout: LayoutPolicy,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_favour_readable_diagrams() {
        let cfg = Config::from_toml("").unwrap();
        assert_eq!(cfg.document.class, "IEEEtran");
        assert_eq!(cfg.document.columns, 2);
        assert_eq!(cfg.spans.diagram, Span::Wide);
        assert_eq!(cfg.spans.plot, Span::Column);
    }

    #[test]
    fn spans_parse_and_envs_map() {
        let cfg = Config::from_toml(
            "[spans]\ndiagram = \"column\"\nplot = \"wide\"\n",
        )
        .unwrap();
        assert_eq!(cfg.spans.for_kind("diagram").latex_env(), "figure");
        assert_eq!(cfg.spans.for_kind("plot").latex_env(), "figure*");
        assert_eq!(cfg.spans.for_kind("table").latex_env(), "figure");
        assert_eq!(cfg.spans.for_kind("diagram").latex_width(), "\\columnwidth");
    }

    #[test]
    fn typography_defaults_and_guards() {
        let t = Config::from_toml("").unwrap().typography;
        assert!(t.keep_with_next);
        assert!(t.ragged_bottom);
        assert_eq!(t.min_lines, 2);
        let lines = t.setup_lines();
        assert_eq!(lines.first().unwrap(), "\\makeatletter");
        assert_eq!(lines.last().unwrap(), "\\makeatother");
        // The hook carries every penalty, the pinned @clubpenalty
        // (LaTeX restores clubpenalty from it after a heading) and
        // no-shrink in-text float spacing.
        let hook = lines.iter().find(|l| l.starts_with("\\AtBeginDocument")).unwrap();
        for want in [
            "\\clubpenalty=\\@M",
            "\\widowpenalty=\\@M",
            "\\displaywidowpenalty=\\@M",
            "\\@clubpenalty=\\@M",
            "\\raggedbottom",
            "\\setlength{\\intextsep}{1\\baselineskip\\@plus.25\\baselineskip\\@minus\\z@}",
        ] {
            assert!(hook.contains(want), "hook lacks {want}: {hook}");
        }
        // `\ikatkeep` measures instead of reserving rubber glue.
        let keep = lines.iter().find(|l| l.contains("ikatkeep")).unwrap();
        assert!(keep.starts_with("\\providecommand\\ikatkeep[1]{"), "got: {keep}");
        assert!(keep.contains("\\pagegoal") && keep.contains("\\penalty-\\@M"));
        // Off emits nothing: free breaks are already the default.
        let off = Config::from_toml("[typography]\nkeep_with_next = false\n").unwrap().typography;
        assert!(off.setup_lines().is_empty());
    }

    #[test]
    fn ragged_bottom_is_a_kill_switch() {
        let t = Config::from_toml("[typography]\nragged_bottom = false\n").unwrap().typography;
        let lines = t.setup_lines();
        let hook = lines.iter().find(|l| l.starts_with("\\AtBeginDocument")).unwrap();
        assert!(!hook.contains("\\raggedbottom"), "got: {hook}");
        // The rest of the guards still ship.
        assert!(hook.contains("\\widowpenalty=\\@M"));
        assert!(hook.contains("\\intextsep"));
    }

    #[test]
    fn headings_are_ragged_only_where_the_class_justifies_them() {
        let lines = Config::from_toml("").unwrap().typography.setup_lines();
        let let_line = lines
            .iter()
            .position(|l| l == "\\let\\ikat@hangfrom\\@hangfrom")
            .expect("heading hook captures the kernel macro");
        // Patched after the class's style hook ran, so `\leftskip`
        // still says what that style asked for. Parameter signs are
        // single: the definition rides the preamble, not a hook
        // argument.
        assert_eq!(
            lines[let_line + 1],
            "\\def\\@hangfrom#1{\\ikat@hangfrom{#1}\\ikat@headstyle}"
        );
        // Centred (fil leftskip) and indented headings keep their
        // style; only a plain flush-left one goes ragged.
        let style = &lines[let_line + 2];
        assert_eq!(
            style,
            "\\def\\ikat@headstyle{\\ifnum\\gluestretchorder\\leftskip>\\z@\\else\
             \\ifdim\\leftskip>\\z@\\else\\raggedright\\fi\\fi}"
        );
        assert!(style.contains("\\raggedright"), "got: {style}");
        // It rides the same `\makeatletter` block as the rest.
        assert_eq!(lines.first().unwrap(), "\\makeatletter");
        assert_eq!(lines.last().unwrap(), "\\makeatother");
        // The kill switch removes it with everything else.
        let off = Config::from_toml("[typography]\nkeep_with_next = false\n").unwrap().typography;
        assert!(!off.setup_lines().iter().any(|l| l.contains("\\@hangfrom")));
        // `ragged_bottom` is only about column bottoms.
        let flat = Config::from_toml("[typography]\nragged_bottom = false\n").unwrap().typography;
        assert!(flat.setup_lines().iter().any(|l| l.contains("\\@hangfrom")));
    }

    #[test]
    fn keep_line_scales_with_min_lines() {
        let t = Config::from_toml("").unwrap().typography;
        assert_eq!(t.keep_line(), "\\ikatkeep{3\\baselineskip}");
        let t4 = Config::from_toml("[typography]\nmin_lines = 4\n").unwrap().typography;
        assert_eq!(t4.keep_line(), "\\ikatkeep{5\\baselineskip}");
    }

    #[test]
    fn template_table_parses() {
        let cfg = Config::from_toml(
            "[template]\npreamble_file = \"head.tex\"\npreamble_append = [\"\\\\usepackage{natbib}\"]\n",
        )
        .unwrap();
        assert_eq!(cfg.template.preamble_file, "head.tex");
        assert_eq!(cfg.template.preamble_append, vec!["\\usepackage{natbib}"]);
        assert!(Config::from_toml("").unwrap().template.preamble_append.is_empty());
    }

    #[test]
    fn template_flag_parses() {
        let cfg = Config::from_toml("[template]\nabstract_before_maketitle = true\n").unwrap();
        assert!(cfg.template.abstract_before_maketitle);
        assert!(!Config::from_toml("").unwrap().template.abstract_before_maketitle);
    }

    #[test]
    fn picture_falls_back_to_diagram() {
        let cfg = Config::from_toml("").unwrap();
        assert_eq!(cfg.spans.for_kind("picture"), Span::Wide);
        let cfg = Config::from_toml("[spans]\npicture = \"column\"\n").unwrap();
        assert_eq!(cfg.spans.for_kind("picture"), Span::Column);
        assert_eq!(cfg.spans.for_kind("diagram"), Span::Wide);
    }

    #[test]
    fn pos_parses_strictly() {
        assert_eq!(Pos::parse("both"), Ok(Pos::Both));
        assert_eq!(Pos::Both.latex_spec(), "[!tb]");
        assert_eq!(Pos::Barrier.latex_spec(), "[t]");
        assert!(Pos::parse("center").is_err());
    }

    #[test]
    fn float_setup_lines_only_nondefaults() {
        assert!(Config::from_toml("").unwrap().floats.setup_lines().is_empty());
        let cfg = Config::from_toml("[floats]\ntopfraction = 0.9\nbottomnumber = 2\n").unwrap();
        let lines = cfg.floats.setup_lines();
        assert!(lines.contains(&"\\renewcommand{\\topfraction}{0.9}".to_string()));
        assert!(lines.contains(&"\\setcounter{bottomnumber}{2}".to_string()));
        assert_eq!(lines.len(), 2);
        assert!(cfg.floats.barrier_sections == false);
    }

    #[test]
    fn bad_toml_is_an_error_string() {
        assert!(Config::from_toml("[spans\ndiagram = 42\n").is_err());
    }

    #[test]
    fn geometry_derives_from_the_document() {
        // A one-column `article` without a template head: the generated
        // preamble sets no geometry package, so the class default
        // (360pt = 12.65cm) is the page the weaver actually gets — not
        // the 8.9cm IEEE column (I-02).
        let cfg = Config::from_toml("[document]\nclass = \"article\"\ncolumns = 1\n").unwrap();
        let g = cfg.geometry();
        assert_eq!(g.columns, 1);
        assert_eq!((g.column_cm, g.textwidth_cm, g.textheight_cm), (12.65, 12.65, 19.03));
        assert!(!g.has_wide(), "one column: figure* spans nothing extra");
        // `twocolumn` article: 16.48cm text, 8.07cm columns.
        let g = Config::from_toml(
            "[document]\nclass = \"article\"\nclass_options = [\"twocolumn\"]\ncolumns = 2\n",
        )
        .unwrap()
        .geometry();
        assert_eq!((g.column_cm, g.textwidth_cm, g.textheight_cm), (8.07, 16.48, 19.03));
        assert!(g.has_wide());
    }

    #[test]
    fn explicit_layout_keys_beat_the_derivation() {
        let cfg = Config::from_toml(
            "[document]\nclass = \"article\"\ncolumns = 1\n[layout]\ncolumn_cm = 9.0\ntextwidth_cm = 18.0\n",
        )
        .unwrap();
        assert_eq!(cfg.layout.column_cm, 9.0, "explicit key wins");
        assert_eq!(cfg.layout.textwidth_cm, 18.0);
        assert_eq!(cfg.layout.textheight_cm, 19.03, "underived key still derives");
    }

    #[test]
    fn geometry_derives_from_the_template_head() {
        // A head owns the geometry: `article-1col` sets `margin=1in`.
        let cfg = Config::from_toml(
            "[document]\nclass = \"article\"\ncolumns = 1\n[template]\npreamble_file = \"article-1col-head.tex\"\n",
        )
        .unwrap();
        assert_eq!((cfg.layout.column_cm, cfg.layout.textwidth_cm), (16.51, 16.51));
        assert_eq!(cfg.layout.textheight_cm, 22.86);
        // Three multicol columns: 5.95cm each in an 18.54cm measure.
        let cfg = Config::from_toml(
            "[document]\nclass = \"article\"\ncolumns = 3\n[template]\npreamble_file = \"article-3col-head.tex\"\n",
        )
        .unwrap();
        assert_eq!((cfg.layout.column_cm, cfg.layout.textwidth_cm), (5.95, 18.54));
        assert!(cfg.geometry().has_wide());
        // The default document is the IEEEtran conference shape: the
        // calibrated policy values, unchanged (see `PROBED_GEOMETRY`).
        let g = Config::from_toml("").unwrap().geometry();
        assert_eq!((g.columns, g.column_cm, g.textwidth_cm, g.textheight_cm), (2, 8.9, 17.8, 23.0));
    }

    #[test]
    fn geometry_falls_back_to_the_margins() {
        // A head we did not probe: Letter paper minus `[document] margins`.
        let cfg = Config::from_toml(
            "[document]\nclass = \"report\"\ncolumns = 1\nmargins = \"1in\"\n",
        )
        .unwrap();
        assert_eq!((cfg.layout.column_cm, cfg.layout.textwidth_cm), (16.51, 16.51));
        assert_eq!(cfg.layout.textheight_cm, 22.86);
        // Unparseable margins keep the calibrated IEEE defaults.
        let cfg = Config::from_toml("[document]\nclass = \"report\"\nmargins = \"wide\"\n").unwrap();
        assert_eq!((cfg.layout.column_cm, cfg.layout.textwidth_cm), (8.9, 17.8));
    }

    #[test]
    fn margins_parse_tex_dimensions() {
        let close = |a: Option<f64>, b: f64| (a.unwrap() - b).abs() < 1e-6;
        assert!(close(margins_cm("0.75in"), 1.905));
        assert!(close(margins_cm("2cm"), 2.0));
        assert!(close(margins_cm("25.4mm"), 2.54));
        assert!(close(margins_cm("1.5"), 1.5), "bare number is cm");
        assert!(close(margins_cm("72.27pt"), 2.54));
        assert!(close(margins_cm("6pc"), 72.0 * 2.54 / 72.27), "6pc = 72pt");
        assert_eq!(margins_cm("wide"), None);
        assert_eq!(margins_cm(""), None);
    }

    #[test]
    fn geometry_columns_never_below_one() {
        let cfg = Config::from_toml("[document]\nclass = \"article\"\ncolumns = 0\n").unwrap();
        assert_eq!(cfg.geometry().columns, 1);
        assert!(!cfg.geometry().has_wide());
    }
}
