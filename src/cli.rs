//! The command line (stage R4): one clap tree, one `run` entry.
//!
//! `python/ikat/cli.py` used to own this: 655 lines of argparse and
//! 15 marshalling subcommands that each re-derived what the library
//! already knew. Everything lives here now — the argument tree, the
//! dispatch and the output — and two thin hosts call in:
//!
//! * `src/main.rs` → `run`, the native `ikat` binary (no Python);
//! * `_core.cli_main(argv)` → `run_with`, the `pip install` console
//!   script, whose `python/ikat/cli.py` is a shim.
//!
//! Output and stdin cross a [`CliIo`] seam instead of writing to file
//! descriptors: the native binary talks to the process stdio, the
//! Python host talks to `sys.stdout`/`sys.stderr`/`sys.stdin`, so
//! `pytest`'s `capsys` and a monkeypatched `sys.stdin` keep working
//! (tests/test_surface.py is unmodified by this stage).
//!
//! Two rules this module keeps, because the surface tests pin them:
//! exit code 1 (message on stderr) for the `ValueError` /
//! `FileNotFoundError` class, exit code 2 for a malformed command
//! line, and the message text of every failure exactly as the Python
//! bodies printed it.

#![cfg(feature = "cli")]

use std::io::Write;
use std::path::{Path, PathBuf};

use clap::{ArgAction, CommandFactory, Parser, Subcommand};

use crate::document::{self, HostError};
use crate::error;
use crate::model::{BuildResult, BuildSpec};
// Stage P2 of `docs/PLAN-RENDER.md`: the `render` / `overview` verbs.
#[cfg(feature = "render")]
use crate::render;

// ────────────────────────────────────────────────────────────────
// host seam: output, stdin, the destinations Python still owns
// ────────────────────────────────────────────────────────────────

/// Where a command writes, reads its stdin and asks for policy the
/// host still owns.
///
/// Write failures are ignored on purpose: a closed stdout is what
/// `print` did too (the process dies with the reader, not with a
/// traceback about a broken pipe).
pub trait CliIo {
    /// stdout, verbatim (the caller adds newlines).
    fn out(&mut self, text: &str);
    /// stderr, verbatim.
    fn err(&mut self, text: &str);
    /// `sys.stdin.read()` / stdin to EOF.
    fn read_stdin(&mut self) -> Result<String, String>;
    /// `skills install` targets when no `--dest` was given.
    fn skill_destinations(&mut self, project: bool) -> Vec<PathBuf>;
}

/// The process's own stdio: what the native binary uses.
pub struct Stdio<O: Write, E: Write> {
    pub out: O,
    pub err: E,
}

impl<O: Write, E: Write> CliIo for Stdio<O, E> {
    fn out(&mut self, text: &str) {
        let _ = self.out.write_all(text.as_bytes());
        let _ = self.out.flush();
    }

    fn err(&mut self, text: &str) {
        let _ = self.err.write_all(text.as_bytes());
        let _ = self.err.flush();
    }

    fn read_stdin(&mut self) -> Result<String, String> {
        let mut raw = Vec::new();
        std::io::Read::read_to_end(&mut std::io::stdin(), &mut raw)
            .map_err(|e| format!("stdin: {e}"))?;
        Ok(String::from_utf8_lossy(&raw).into_owned())
    }

    fn skill_destinations(&mut self, project: bool) -> Vec<PathBuf> {
        crate::skills::default_destinations(project)
    }
}

// ────────────────────────────────────────────────────────────────
// the argument tree
// ────────────────────────────────────────────────────────────────

/// `ikat` — one command, the fifteen verbs the argparse tree had (plus
/// `mcp` where the Rust MCP server is compiled in), same flag
/// vocabulary.
#[derive(Parser, Debug)]
#[command(
    name = "ikat",
    about = "Weave Markdown into camera-ready LaTeX.",
    // `help` is a real verb here (it also serves the registry JSON),
    // so clap must not add a generated one next to it.
    disable_help_subcommand = true
)]
pub struct Cli {
    #[command(subcommand)]
    command: Option<Cmd>,
}

#[derive(Subcommand, Debug)]
enum Cmd {
    #[command(about = "md -> .tex -> .pdf in one go")]
    Build(BuildArgs),
    #[command(about = "md -> .tex on stdout (no TeX needed)")]
    Weave(WeaveArgs),
    #[command(about = "measure floats, suggest span/pos/width (no TeX needed)")]
    Layout(LayoutArgs),
    #[command(about = "report missing TeX packages for a .tex file")]
    Check(CheckArgs),
    #[command(about = "list shipped preamble heads")]
    Templates(TemplateDirArgs),
    #[command(about = "print a shipped preamble head")]
    Template(TemplateArgs),
    #[command(about = "mermaid flowchart -> tikzpicture on stdout")]
    Flowchart(SingleFileArgs),
    #[command(
        about = "grouped bar chart -> tikzpicture on stdout (JSON payload: title, ylabel, \
                 group_labels, series_names, values, mins, maxs; optional log_y, refline \
                 [x0,x1,y,label], legend, width)"
    )]
    Barchart(ChartArgs),
    #[command(
        about = "line plot -> tikzpicture on stdout (JSON payload: title, xlabel, ylabel, xs, \
                 names, yss, errs; optional legend, width)"
    )]
    Lineplot(ChartArgs),
    #[command(about = "one mermaid/chart fence -> figure PDF")]
    Standalone(StandaloneArgs),
    // Stage P2 of `docs/PLAN-RENDER.md`: the pdfium-backed exports. A
    // wheel that does not ship the `render` feature has neither verb,
    // so its clap tree (and the R0 `cli_help.txt` fixture) stays put.
    #[cfg(feature = "render")]
    #[command(about = "PDF pages -> one image file per page")]
    Render(RenderArgs),
    #[cfg(feature = "render")]
    #[command(about = "PDF pages -> overview sheets (N-up)")]
    Overview(OverviewArgs),
    #[command(about = "list shipped skeleton documents")]
    Skeletons(TemplateDirArgs),
    #[command(about = "print a shipped skeleton document")]
    Skeleton(SkeletonArgs),
    #[command(about = "Bundled agent skill packs (list/show/install)")]
    Skills(SkillsArgs),
    #[command(about = "print ikat version")]
    Version,
    #[command(about = "list commands, or one command's flags (`ikat help CMD`)")]
    Help(HelpArgs),
    // Stage R6: the Rust MCP server (the R5 follow-up) is a verb only
    // where the server is compiled in. The wheel builds `python,cli`
    // without `mcp`, so the pip CLI's tree — and the R0 `cli_help.txt`
    // fixture it renders — does not change.
    #[cfg(feature = "mcp")]
    #[command(about = "serve the agent tools over MCP on stdio (no Python needed)")]
    Mcp,
}

/// `[--template-dir DIR]`: the override library heads and skeletons
/// are read from, before `$IKAT_TEMPLATE_DIR` and the embedded copies.
const TEMPLATE_DIR_HELP: &str = "read heads/skeletons from DIR first (then $IKAT_TEMPLATE_DIR, \
                                 then the embedded copies)";

const ENGINE_HELP: &str = "pdflatex (default), tectonic, or texres";

#[derive(clap::Args, Debug)]
struct TemplateDirArgs {
    #[arg(long, value_name = "DIR", help = TEMPLATE_DIR_HELP)]
    template_dir: Option<String>,
}

#[derive(clap::Args, Debug)]
struct TemplateArgs {
    name: String,
    #[arg(long = "show-preset", action = ArgAction::SetTrue)]
    show_preset: bool,
    #[arg(long, value_name = "DIR", help = TEMPLATE_DIR_HELP)]
    template_dir: Option<String>,
}

/// `skeleton NAME`: the head-only flags (`--show-preset`) stay on
/// `template`, as they always were.
#[derive(clap::Args, Debug)]
struct SkeletonArgs {
    name: String,
    #[arg(long, value_name = "DIR", help = TEMPLATE_DIR_HELP)]
    template_dir: Option<String>,
}

#[derive(clap::Args, Debug)]
struct SingleFileArgs {
    #[arg(help = "file or - for stdin")]
    file: String,
    // Stage L1b: the diagram's width budget. Without it the picture
    // keeps its natural size (the historical output, byte for byte).
    #[arg(
        long,
        value_name = "W",
        help = "wrap long node labels to fit W cm (default: natural size)"
    )]
    width: Option<String>,
}

#[derive(clap::Args, Debug)]
struct ChartArgs {
    #[arg(help = "JSON file or - for stdin")]
    file: Option<String>,
    #[arg(long, value_name = "PRESET", help = "preset JSON file or - for stdin (conflicts with FILE)")]
    preset: Option<String>,
    #[arg(long, value_name = "LEGEND", help = "position keyword (overrides payload)")]
    legend: Option<String>,
    #[arg(
        long,
        value_name = "W",
        // `--width -1` has to reach the range check (argparse's
        // wording), not clap's "unknown argument" path.
        allow_hyphen_values = true,
        help = "fill (default) or a fraction of \\linewidth, 0.2..1.0"
    )]
    width: Option<String>,
}

#[derive(clap::Args, Debug)]
struct StandaloneArgs {
    #[arg(help = "markdown file or - for stdin")]
    md: String,
    #[arg(long, value_name = "OUT", help = "PDF path (default fig.pdf)")]
    out: Option<String>,
    #[arg(long, value_name = "ENGINE", default_value = "pdflatex", help = ENGINE_HELP)]
    engine: String,
}

/// `ikat render PDF`: one image file per selected page
/// (`docs/PLAN-RENDER.md` §2). `--dpi` and `--width` are a clap conflict, so
/// the pair never reaches the renderer.
#[cfg(feature = "render")]
#[derive(clap::Args, Debug)]
struct RenderArgs {
    #[arg(help = "PDF file to export pages from")]
    pdf: String,
    #[arg(
        long,
        value_name = "SPEC",
        help = "pages to export: N, N-M, N-, -M or all (default: all)"
    )]
    pages: Option<String>,
    #[arg(
        long,
        value_name = "FMT",
        default_value = "png",
        help = "png (default), webp (lossless) or jpg (lossy, --quality)"
    )]
    format: String,
    #[arg(
        long,
        value_name = "N",
        conflicts_with = "width",
        help = "raster resolution in dots per inch (default: 150)"
    )]
    dpi: Option<u32>,
    #[arg(
        long,
        value_name = "PX",
        help = "fixed pixel width instead of --dpi (height keeps the aspect)"
    )]
    width: Option<u32>,
    #[arg(long, value_name = "N", default_value_t = 90, help = "jpg quality, 1-100")]
    quality: u8,
    #[arg(
        short,
        long,
        value_name = "DIR",
        help = "output directory (default: <pdf dir>/<stem>-pages/)"
    )]
    out: Option<String>,
    #[arg(long, value_name = "PATH", help = "pdfium library file or its directory")]
    pdfium: Option<String>,
}

/// `ikat overview PDF`: the selected pages tiled onto overview sheets
/// (`docs/PLAN-RENDER.md` §2).
#[cfg(feature = "render")]
#[derive(clap::Args, Debug)]
struct OverviewArgs {
    #[arg(help = "PDF file to place pages from")]
    pdf: String,
    #[arg(
        long,
        value_name = "SPEC",
        help = "pages to place, in this order: N, N-M, N-, -M or all (default: all)"
    )]
    pages: Option<String>,
    #[arg(
        long,
        value_name = "N",
        help = "pages per overview sheet (default: every selected page)"
    )]
    per_sheet: Option<u16>,
    #[arg(
        long,
        value_name = "C",
        help = "columns per sheet (default: ceil(sqrt(pages per sheet)))"
    )]
    cols: Option<u16>,
    #[arg(
        long,
        value_name = "FMT",
        default_value = "png",
        help = "png (default), webp, jpg, or pdf for a vector N-up sheet"
    )]
    format: String,
    #[arg(
        long,
        value_name = "PX",
        default_value_t = 400,
        help = "width of one page tile, in pixels"
    )]
    tile_width: u32,
    #[arg(
        long,
        value_name = "PX",
        default_value_t = 16,
        help = "gap between tiles and around the border, in pixels (pt for pdf)"
    )]
    gap: u32,
    #[arg(
        long,
        value_name = "COLOR",
        default_value = "white",
        help = "white (default), transparent (png/webp) or #rrggbb"
    )]
    background: String,
    #[arg(long, value_name = "N", default_value_t = 90, help = "jpg quality, 1-100")]
    quality: u8,
    #[arg(
        short,
        long,
        value_name = "FILE",
        help = "output file (default: <pdf dir>/<stem>-overview.<ext>; several sheets \
                get -01, -02, …)"
    )]
    out: Option<String>,
    #[arg(long, value_name = "PATH", help = "pdfium library file or its directory")]
    pdfium: Option<String>,
}

#[derive(clap::Args, Debug)]
struct CheckArgs {
    tex: String,
    #[arg(long, action = ArgAction::SetTrue, help = "tlmgr install what's missing")]
    install: bool,
    #[arg(long, action = ArgAction::SetTrue)]
    verbose: bool,
}

#[derive(clap::Args, Debug)]
struct LayoutArgs {
    md: String,
    #[arg(long, value_name = "TOML")]
    toml: Option<String>,
    #[arg(long, value_name = "SPEC")]
    spec: Option<String>,
    #[arg(long, action = ArgAction::SetTrue, help = "raw suggestion JSON")]
    json: bool,
    #[arg(long, action = ArgAction::SetTrue, help = "rewrite fence attrs in place")]
    apply: bool,
}

#[derive(clap::Args, Debug)]
struct HelpArgs {
    #[arg(help = "a subcommand to explain (default: list every command)")]
    command: Option<String>,
    #[arg(
        long,
        action = ArgAction::SetTrue,
        help = "dump the agent-tool registry (the MCP tool surface) as JSON instead of CLI help; \
                overrides COMMAND"
    )]
    json: bool,
}

/// Front-matter flags shared by `build` and `weave` (M7.10).
#[derive(clap::Args, Debug)]
struct AuthorArgs {
    #[arg(
        long,
        value_name = "NAME",
        help = "full author name; repeatable (replaces the scalar author)"
    )]
    author: Vec<String>,
    #[arg(long, value_name = "INST", help = "institute in display order; repeatable")]
    affiliation: Vec<String>,
    #[arg(
        long = "author-affil",
        value_name = "A:N[,N…]",
        help = "mark author A (1-based) with affiliations N (1-based); repeatable"
    )]
    author_affil: Vec<String>,
    #[arg(
        long,
        value_name = "N",
        default_value_t = 0,
        // `--authors-max -1` is a value, not a flag: argparse took the
        // negative number and the range check below printed the fix.
        allow_hyphen_values = true,
        help = "collapse to the first N names + ', et al.' (0 = never)"
    )]
    authors_max: i64,
}

#[derive(clap::Args, Debug)]
struct WeaveArgs {
    md: String,
    #[arg(long, value_name = "TOML")]
    toml: Option<String>,
    #[arg(long, value_name = "SPEC")]
    spec: Option<String>,
    #[arg(long, value_name = "BIB", help = ".bib file: cite only its keys and name the bibliography after it")]
    bib: Option<String>,
    #[command(flatten)]
    authors: AuthorArgs,
}

#[derive(clap::Args, Debug)]
struct BuildArgs {
    md: String,
    #[arg(long, value_name = "TOML")]
    toml: Option<String>,
    #[arg(long, value_name = "OUTDIR")]
    outdir: Option<String>,
    #[arg(long, value_name = "SPEC", help = "BuildSpec JSON (diagrams/plots/captions/...)")]
    spec: Option<String>,
    #[arg(long, value_name = "BIB", help = ".bib file: cite only its keys and name the bibliography after it")]
    bib: Option<String>,
    #[command(flatten)]
    authors: AuthorArgs,
    #[arg(long, value_name = "ENGINE", default_value = "pdflatex", help = ENGINE_HELP)]
    engine: String,
    #[arg(long, value_name = "BIB_STYLE")]
    bib_style: Option<String>,
    #[arg(long, action = ArgAction::SetTrue)]
    ensure_packages: bool,
    #[arg(long, action = ArgAction::SetTrue, help = "stop after .tex (no TeX needed)")]
    no_pdf: bool,
}

#[derive(clap::Args, Debug)]
struct SkillsArgs {
    #[command(subcommand)]
    command: SkillsCmd,
}

#[derive(Subcommand, Debug)]
enum SkillsCmd {
    #[command(about = "List the bundled skills and what triggers them")]
    List,
    #[command(about = "Print one bundled SKILL.md verbatim")]
    Show {
        #[arg(help = "Bundled skill name (see `ikat skills list`)")]
        name: String,
    },
    #[command(about = "Copy the bundled skills into agent skill directories")]
    Install {
        #[arg(
            long,
            value_name = "DIR",
            help = "Skills directory to install into (repeatable). Default: ~/.claude/skills, \
                    ~/.config/opencode/skills, ~/.pi/agent/skills, ~/.agents/skills"
        )]
        dest: Vec<String>,
        #[arg(
            long,
            action = ArgAction::SetTrue,
            help = "Install into ./.claude/skills, ./.opencode/skills and ./.agents/skills instead"
        )]
        project: bool,
        #[arg(
            long,
            value_name = "NAME",
            help = "Only this skill (repeatable). Default: every bundled skill"
        )]
        skill: Vec<String>,
        #[arg(long, action = ArgAction::SetTrue, help = "Overwrite existing skill directories")]
        force: bool,
    },
}

// ────────────────────────────────────────────────────────────────
// entry points
// ────────────────────────────────────────────────────────────────

/// The native binary's entry: process stdio, exit code back.
///
/// On Windows the writers are [`crate::console`]'s, so a cp1252
/// terminal renders UTF-8 text instead of mojibake (and a redirected
/// stream still gets plain bytes); elsewhere they are the process's own
/// `stdout`/`stderr`.
pub fn run<I: IntoIterator<Item = String>>(args: I) -> i32 {
    let (mut out, mut err) = std_writers();
    run_with_writers(args, &mut out, &mut err)
}

#[cfg(not(windows))]
fn std_writers() -> (std::io::Stdout, std::io::Stderr) {
    (std::io::stdout(), std::io::stderr())
}

#[cfg(windows)]
fn std_writers() -> (crate::console::Console, crate::console::Console) {
    (crate::console::Console::stdout(), crate::console::Console::stderr())
}

/// Same, with the host's own writers (the Python host hands over its
/// `sys.stdout`/`sys.stderr` through `_core.cli_main`).
pub fn run_with_writers<I: IntoIterator<Item = String>>(
    args: I,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let mut io = Stdio { out, err };
    run_with(args, &mut io)
}

/// Parse `args` (without the program name) and run one command.
///
/// Exit codes are argparse's: 0 success, 1 for a failed operation
/// (message on stderr), 2 for a malformed command line.
pub fn run_with<I: IntoIterator<Item = String>>(args: I, io: &mut dyn CliIo) -> i32 {
    let argv: Vec<String> = std::iter::once("ikat".to_string())
        .chain(args.into_iter())
        .collect();
    let cli = match Cli::try_parse_from(&argv) {
        Ok(cli) => cli,
        Err(failure) => return report_parse_failure(failure, io),
    };
    match cli.command {
        // Bare `ikat`: help, not an error.
        None => {
            print_root_help(io);
            0
        }
        Some(command) => dispatch(command, io),
    }
}

fn report_parse_failure(failure: clap::Error, io: &mut dyn CliIo) -> i32 {
    use clap::error::ErrorKind;
    match failure.kind() {
        ErrorKind::DisplayHelp | ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand => {
            io.out(&failure.render().to_string());
            0
        }
        _ => {
            io.err(&failure.render().to_string());
            2
        }
    }
}

fn print_root_help(io: &mut dyn CliIo) {
    io.out(&Cli::command().render_help().to_string());
}

fn dispatch(command: Cmd, io: &mut dyn CliIo) -> i32 {
    match command {
        Cmd::Build(args) => cmd_build(args, io),
        Cmd::Weave(args) => cmd_weave(args, io),
        Cmd::Layout(args) => cmd_layout(args, io),
        Cmd::Check(args) => cmd_check(args, io),
        Cmd::Templates(args) => cmd_templates(args, io),
        Cmd::Template(args) => cmd_template(args, io),
        Cmd::Flowchart(args) => cmd_flowchart(args, io),
        Cmd::Barchart(args) => cmd_chart(args, ChartKind::Bar, io),
        Cmd::Lineplot(args) => cmd_chart(args, ChartKind::Line, io),
        Cmd::Standalone(args) => cmd_standalone(args, io),
        #[cfg(feature = "render")]
        Cmd::Render(args) => cmd_render(args, io),
        #[cfg(feature = "render")]
        Cmd::Overview(args) => cmd_overview(args, io),
        Cmd::Skeletons(args) => cmd_skeletons(args, io),
        Cmd::Skeleton(args) => cmd_skeleton(args, io),
        Cmd::Skills(args) => cmd_skills(args.command, io),
        Cmd::Version => {
            io.out(env!("CARGO_PKG_VERSION"));
            io.out("\n");
            0
        }
        Cmd::Help(args) => cmd_help(args, io),
        #[cfg(feature = "mcp")]
        Cmd::Mcp => cmd_mcp(io),
    }
}

/// `ikat mcp`: the registry's tools over MCP on the process's stdio,
/// until the peer disconnects. Protocol output is not [`CliIo`]'s —
/// `rmcp` owns the transport — so only a failed start reaches stderr.
#[cfg(feature = "mcp")]
fn cmd_mcp(io: &mut dyn CliIo) -> i32 {
    match crate::mcp::serve_stdio() {
        Ok(()) => 0,
        Err(error) => fail(io, "mcp", error),
    }
}

// ────────────────────────────────────────────────────────────────
// shared failure shapes
// ────────────────────────────────────────────────────────────────

/// `ikat {cmd}: {message}` on stderr, exit 1 — the `print(f"ikat
/// {cmd}: {e}")` half of `main`.
fn fail(io: &mut dyn CliIo, cmd: &str, message: impl std::fmt::Display) -> i32 {
    io.err(&format!("ikat {cmd}: {message}\n"));
    1
}

/// A `ValueError` body printed bare (`except ValueError: print(e)`),
/// exit 1.
fn fail_bare(io: &mut dyn CliIo, message: impl std::fmt::Display) -> i32 {
    io.err(&format!("{message}\n"));
    1
}

/// `HostError::Value` is a `ValueError`: the commands that caught
/// those printed the body alone; everything else reached `main`'s
/// handler and got the `ikat {cmd}: ` prefix.
fn fail_host(io: &mut dyn CliIo, cmd: &str, failure: HostError) -> i32 {
    match failure {
        HostError::Value(message) => fail_bare(io, message),
        other => fail(io, cmd, other),
    }
}

// ────────────────────────────────────────────────────────────────
// build / weave
// ────────────────────────────────────────────────────────────────

fn cmd_build(args: BuildArgs, io: &mut dyn CliIo) -> i32 {
    let input = match spec_from_json(args.spec.as_deref()) {
        Ok(input) => input,
        Err(message) => return fail(io, "build", message),
    };
    let mut spec = input.spec;
    if let Some(style) = args.bib_style.as_ref() {
        spec.bib_style = style.clone();
    }
    if let Some(bib) = args.bib.as_deref() {
        if let Err(message) = apply_bib(&mut spec, bib, input.names_bibliography) {
            return fail(io, "build", message);
        }
    }
    let authors = args.authors;
    if let Err(message) = apply_authors(
        &mut spec,
        &authors.author,
        &authors.affiliation,
        &authors.author_affil,
        authors.authors_max,
    ) {
        // `cmd_build` printed this itself, without the command prefix.
        return fail_bare(io, message);
    }
    warn_placeholder_author(io, "build", &spec);
    let outdir = PathBuf::from(args.outdir.unwrap_or_else(|| ".".to_string()));
    if let Err(e) = std::fs::create_dir_all(&outdir) {
        return fail(io, "build", HostError::io(&e, &outdir));
    }
    // N-2: bibtex only reads the outdir, so the `.bib` has to be there
    // under the name `\bibliography{}` asks for.
    if let Some(bib) = args.bib.as_deref() {
        if let Err(message) = stage_bib(&spec, bib, &outdir) {
            return fail(io, "build", message);
        }
    }
    let stem = file_stem(&args.md);
    let tex_path = outdir.join(format!("{stem}.tex"));
    let result = match weave_from_paths(&args.md, args.toml.as_deref(), &spec) {
        Ok(result) => result,
        Err(failure) => return fail_host(io, "build", failure),
    };
    if let Err(e) = document::write_text(&tex_path, &result.tex) {
        return fail(io, "build", e);
    }
    io.out(&format!(
        "tex: {} (diagrams={} tables={})\n",
        document::path_str(&tex_path),
        result.n_diagrams,
        result.n_tables
    ));
    for note in &result.notes {
        io.err(&format!("ikat build: {note}\n"));
    }
    if args.no_pdf {
        return 0;
    }
    // N-2: a citation the build cannot resolve prints `[?]` and still
    // exits 0; say so before the compile rather than after.
    if let Some(note) = crate::compile::bib_note(&outdir, &format!("{stem}.tex")) {
        io.err(&format!("ikat build: {note}\n"));
    }
    let pdf = match crate::compile::compile_pdf(
        &outdir,
        &format!("{stem}.tex"),
        args.ensure_packages,
        &args.engine,
    ) {
        Ok(pdf) => pdf,
        Err(e) => return fail(io, "build", format!("compile failed: {e}")),
    };
    io.out(&format!(
        "pdf: {} ({} bytes)\n",
        document::path_str(&pdf),
        file_size(&pdf)
    ));
    0
}

fn cmd_weave(args: WeaveArgs, io: &mut dyn CliIo) -> i32 {
    let input = match spec_from_json(args.spec.as_deref()) {
        Ok(input) => input,
        Err(message) => return fail(io, "weave", message),
    };
    let mut spec = input.spec;
    if let Some(bib) = args.bib.as_deref() {
        if let Err(message) = apply_bib(&mut spec, bib, input.names_bibliography) {
            return fail(io, "weave", message);
        }
    }
    let authors = args.authors;
    if let Err(message) = apply_authors(
        &mut spec,
        &authors.author,
        &authors.affiliation,
        &authors.author_affil,
        authors.authors_max,
    ) {
        return fail_bare(io, message);
    }
    warn_placeholder_author(io, "weave", &spec);
    let result = match weave_from_paths(&args.md, args.toml.as_deref(), &spec) {
        Ok(result) => result,
        Err(failure) => return fail_host(io, "weave", failure),
    };
    io.out(&result.tex);
    if !result.tex.ends_with('\n') {
        io.out("\n");
    }
    for note in &result.notes {
        io.err(&format!("ikat weave: {note}\n"));
    }
    0
}

/// The weave both verbs share: `build_from_paths` when a toml was
/// given, else the string build with `with_file`'s attribution.
fn weave_from_paths(
    md_path: &str,
    toml_path: Option<&str>,
    spec: &BuildSpec,
) -> Result<BuildResult, HostError> {
    if let Some(toml_path) = toml_path {
        return document::build_paths(Path::new(md_path), Path::new(toml_path), spec);
    }
    let md = document::read_text(Path::new(md_path))?;
    // `with_file`'s rule: a value error from the string build gets the
    // manuscript attribution; host errors keep their own exception.
    document::build_document(&md, "", spec).map_err(|failure| match failure {
        HostError::Value(message) => HostError::Value(error::with_file(
            &document::path_str(Path::new(md_path)),
            None,
            &message,
        )),
        other => other,
    })
}

/// `--bib PATH`: the file's keys are the citation filter, and the file
/// names the bibliography (`\bibliography{stem}`) unless `--spec` set
/// `bib_name` itself. Before N-2 it only filtered the keyset, so the
/// `.tex` kept naming `refs-paper`, bibtex found nothing and every
/// citation printed `[?]`.
fn apply_bib(
    spec: &mut BuildSpec,
    bib_path: &str,
    names_bibliography: bool,
) -> Result<(), String> {
    let source = document::read_text(Path::new(bib_path)).map_err(|e| e.to_string())?;
    spec.bib_keys = crate::table::bib_keys_of(&source).into();
    if !names_bibliography {
        spec.bib_name = crate::compile::py_stem(bib_path);
    }
    Ok(())
}

/// Stage the `--bib` file in the outdir, under the stem (or the
/// spec's own `bib_name`) that `\bibliography{}` will ask bibtex for.
/// An empty `bib_name` wrote no bibliography at all, so nothing is
/// staged: `compile::bib_note` reports that instead.
fn stage_bib(spec: &BuildSpec, bib_path: &str, outdir: &Path) -> Result<(), String> {
    if spec.bib_name.is_empty() {
        return Ok(());
    }
    let name = format!("{}.bib", spec.bib_name);
    let dest = outdir.join(&name);
    let source = Path::new(bib_path);
    let same = match (source.canonicalize(), dest.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };
    if same {
        return Ok(());
    }
    std::fs::copy(source, &dest).map_err(|e| {
        format!(
            "--bib {}: {}",
            error::py_repr(bib_path),
            HostError::io(&e, &dest)
        )
    })?;
    Ok(())
}

/// Probe #9: the fallback author is the maintainer's handle, not the
/// user's name. Warn on stderr when a build would publish it.
fn warn_placeholder_author(io: &mut dyn CliIo, cmd: &str, spec: &BuildSpec) {
    if spec.authors.is_empty() && spec.author == BuildSpec::default().author {
        io.err(&format!(
            "ikat {cmd}: no --author given; using placeholder author {} \
             (override with --author for publish-ready output)\n",
            error::py_repr(&spec.author)
        ));
    }
}

/// `--author` / `--affiliation` / `--author-affil` accumulate onto the
/// spec's front-matter lists (M7.10). Marks are 1-based and
/// human-shaped: `1:1,2` marks author 1 with affiliations 1 and 2.
///
/// Public because `_core.cli_apply_authors` is the Python name the
/// surface test still calls directly (`ikat.cli._apply_authors`).
pub fn apply_authors(
    spec: &mut BuildSpec,
    author: &[String],
    affiliation: &[String],
    author_affil: &[String],
    authors_max: i64,
) -> Result<(), String> {
    let mut authors: Vec<String> = spec.authors.clone();
    authors.extend(author.iter().cloned());
    let mut affiliations: Vec<String> = spec.affiliations.clone();
    affiliations.extend(affiliation.iter().cloned());
    let mut affils: Vec<Vec<i64>> = spec.author_affils.clone();
    for pair in author_affil {
        let bad = || {
            format!(
                "--author-affil wants 'AUTHOR:AFF[,AFF…]' (1-based), got {}",
                error::py_repr(pair)
            )
        };
        let (head, tail) = pair.split_once(':').ok_or_else(bad)?;
        let author_i = parse_int(head).ok_or_else(bad)? - 1;
        let mut marks: Vec<i64> = Vec::new();
        for piece in tail.split(',') {
            marks.push(parse_int(piece).ok_or_else(bad)? - 1);
        }
        if author_i < 0 {
            return Err(format!(
                "--author-affil author number must be >= 1, got {}",
                error::py_repr(pair)
            ));
        }
        while affils.len() <= author_i as usize {
            affils.push(Vec::new());
        }
        affils[author_i as usize].extend(marks);
    }
    if authors_max < 0 {
        return Err(format!("--authors-max must be >= 0, got {authors_max}"));
    }
    spec.authors = authors;
    spec.affiliations = affiliations;
    spec.author_affils = affils;
    spec.authors_max = authors_max;
    Ok(())
}

/// `int(text)`: surrounding whitespace allowed, nothing else.
fn parse_int(text: &str) -> Option<i64> {
    text.trim().parse::<i64>().ok()
}

/// `--spec`'s two facts: the spec itself, and whether the JSON named
/// its own bibliography. `--bib` fills `bib_name` in only when it did
/// not — an explicit `[spec] bib_name` stays authoritative.
struct SpecInput {
    spec: BuildSpec,
    names_bibliography: bool,
}

fn spec_from_json(path: Option<&str>) -> Result<SpecInput, String> {
    let Some(path) = path else {
        return Ok(SpecInput { spec: BuildSpec::default(), names_bibliography: false });
    };
    let text = document::read_text(Path::new(path)).map_err(|e| e.to_string())?;
    // `spec_from_dict`: unknown top-level keys are ignored, entry
    // dicts coerce — both are serde's default behaviour.
    let spec: BuildSpec = serde_json::from_str(&text).map_err(|e| format!("invalid --spec JSON: {e}"))?;
    let names_bibliography = serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|value| value.as_object().map(|map| map.contains_key("bib_name")))
        .unwrap_or(false);
    Ok(SpecInput { spec, names_bibliography })
}

/// `Path(md).stem`: the file name without its last extension.
fn file_stem(path: &str) -> String {
    Path::new(path)
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn file_size(path: &Path) -> u64 {
    std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0)
}

// ────────────────────────────────────────────────────────────────
// layout
// ────────────────────────────────────────────────────────────────

fn cmd_layout(args: LayoutArgs, io: &mut dyn CliIo) -> i32 {
    let spec = match spec_from_json(args.spec.as_deref()) {
        Ok(input) => input.spec,
        Err(message) => return fail(io, "layout", message),
    };
    let (md, toml_src) = match read_md_and_toml(&args.md, args.toml.as_deref()) {
        Ok(pair) => pair,
        Err(failure) => return fail(io, "layout", failure),
    };
    let suggestions = match crate::autolayout::suggest_layout_json(&md, &toml_src, &spec) {
        Ok(json) => json,
        Err(e) => return fail_bare(io, e),
    };
    if args.json {
        io.out(&py_json_indent1(&suggestions));
        io.out("\n");
        return 0;
    }
    if args.apply {
        let (new_md, changed) = match crate::autolayout::apply_layout(&md, &suggestions) {
            Ok(pair) => pair,
            Err(e) => return fail_bare(io, e),
        };
        if changed > 0 {
            if let Err(e) = document::write_text(Path::new(&args.md), &new_md) {
                return fail(io, "layout", e);
            }
        }
        io.out(&format!("applied {changed} placement(s) to {}\n", args.md));
        return 0;
    }
    match crate::autolayout::layout_report(&suggestions) {
        Ok(report) => {
            io.out(&report);
            io.out("\n");
            0
        }
        Err(e) => fail_bare(io, e),
    }
}

fn read_md_and_toml(md_path: &str, toml_path: Option<&str>) -> Result<(String, String), HostError> {
    let md = document::read_text(Path::new(md_path))?;
    let toml_src = match toml_path {
        Some(path) => document::read_text(Path::new(path))?,
        None => String::new(),
    };
    Ok((md, toml_src))
}

// ────────────────────────────────────────────────────────────────
// check
// ────────────────────────────────────────────────────────────────

fn cmd_check(args: CheckArgs, io: &mut dyn CliIo) -> i32 {
    let tex = match document::read_text(Path::new(&args.tex)) {
        Ok(tex) => tex,
        Err(failure) => return fail(io, "check", failure),
    };
    let class = crate::texenv::document_class(&tex).unwrap_or_default();
    let uses_titlesec = crate::texenv::used_packages(&tex)
        .iter()
        .any(|name| name == "titlesec");
    if uses_titlesec && class.starts_with("IEEE") {
        io.err(&format!(
            "ikat check: titlesec under {class} breaks sectioning \
             (use the [typography] keep_with_next guards instead)\n"
        ));
        return 1;
    }
    let report = if args.install {
        crate::compile::ensure(&tex, true)
    } else {
        crate::compile::check(&tex)
    };
    io.out(&py_json_indent1(&report_json(&report, args.install)));
    io.out("\n");
    if args.verbose {
        io.out(&format!("needs: {}\n", py_pairs(&report.needs)));
    }
    if report.ok {
        0
    } else {
        1
    }
}

/// The dict `cmd_check` printed: everything but `needs` (that one is
/// the `--verbose` line), `installed_now`/`hint` only for `--install`.
///
/// A struct, not a map: Python's dict comprehension kept the report's
/// insertion order (`missing`, `unprobed`, `ok`, …), and serde writes
/// fields in declaration order. A `serde_json::Map` would sort them.
#[derive(serde::Serialize)]
struct ReportJson<'a> {
    missing: &'a [String],
    unprobed: &'a [String],
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    installed_now: Option<&'a [String]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    hint: Option<&'a str>,
}

fn report_json(report: &crate::compile::Report, with_install: bool) -> String {
    let shaped = ReportJson {
        missing: &report.missing,
        unprobed: &report.unprobed,
        ok: report.ok,
        installed_now: with_install.then_some(report.installed_now.as_slice()),
        hint: with_install.then_some(report.hint.as_str()),
    };
    serde_json::to_string(&shaped).expect("the check report is plain data")
}

/// Python's `repr` of a list of `(a, b)` string tuples — the
/// `print("needs:", report["needs"])` line.
fn py_pairs(pairs: &[(String, String)]) -> String {
    let items: Vec<String> = pairs
        .iter()
        .map(|(a, b)| format!("({}, {})", error::py_repr(a), error::py_repr(b)))
        .collect();
    format!("[{}]", items.join(", "))
}

// ────────────────────────────────────────────────────────────────
// templates / skeletons
// ────────────────────────────────────────────────────────────────

fn cmd_templates(args: TemplateDirArgs, io: &mut dyn CliIo) -> i32 {
    for name in crate::templates::list_templates(args.template_dir.as_deref().map(Path::new)) {
        io.out(&format!("{name}\n"));
    }
    0
}

fn cmd_skeletons(args: TemplateDirArgs, io: &mut dyn CliIo) -> i32 {
    for name in crate::templates::list_skeletons(args.template_dir.as_deref().map(Path::new)) {
        io.out(&format!("{name}\n"));
    }
    0
}

/// `template_path()`'s `FileNotFoundError`, wording intact.
fn missing_template(io: &mut dyn CliIo, name: &str, template_dir: Option<&str>) -> i32 {
    let mut available = crate::templates::list_templates(template_dir.map(Path::new));
    available.extend(crate::templates::list_skeletons(template_dir.map(Path::new)));
    io.err(&format!(
        "no ikat template {}; have: {}\n",
        error::py_repr(name),
        error::py_list(&available)
    ));
    1
}

fn cmd_template(args: TemplateArgs, io: &mut dyn CliIo) -> i32 {
    let Some(path) = crate::templates::template_path(&args.name, args.template_dir.as_deref())
    else {
        return missing_template(io, &args.name, args.template_dir.as_deref());
    };
    let text = match document::read_text(&path) {
        Ok(text) => text,
        Err(failure) => return fail(io, "template", failure),
    };
    io.out(&text);
    if args.show_preset {
        match crate::templates::preset(&args.name) {
            Some((style, toml)) => {
                io.out(&format!("\n% --- preset: bib_style={style} ---\n"));
                if !toml.is_empty() {
                    io.out(&format!("% --- toml ---\n{toml}"));
                }
            }
            // `template_preset` raised KeyError for a template without
            // a preset; the shell reported it as the bare name.
            None => return fail(io, "template", error::py_repr(&args.name)),
        }
    }
    0
}

fn cmd_skeleton(args: SkeletonArgs, io: &mut dyn CliIo) -> i32 {
    let Some(path) = crate::templates::template_path(&args.name, args.template_dir.as_deref())
    else {
        return missing_template(io, &args.name, args.template_dir.as_deref());
    };
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    if !stem.starts_with("skeleton-") {
        io.err(&format!(
            "ikat skeleton: {} is a head, not a skeleton\n",
            error::py_repr(&args.name)
        ));
        return 1;
    }
    match document::read_text(&path) {
        Ok(text) => {
            io.out(&text);
            0
        }
        Err(failure) => fail(io, "skeleton", failure),
    }
}

// ────────────────────────────────────────────────────────────────
// flowchart / charts
// ────────────────────────────────────────────────────────────────

fn read_source(io: &mut dyn CliIo, path: &str) -> Result<String, String> {
    let text = if path == "-" {
        io.read_stdin()?
    } else {
        document::read_text(Path::new(path)).map_err(|e| e.to_string())?
    };
    // N-3: a PowerShell pipe writes U+FEFF ahead of the payload, and
    // the unicode gate rejects it as an unrepresentable character; drop
    // one here, before the gate or any parser sees it.
    Ok(crate::unicode::strip_bom(&text).to_string())
}

fn cmd_flowchart(args: SingleFileArgs, io: &mut dyn CliIo) -> i32 {
    // `--width` is the space the picture has to live in (cm): the
    // labels wrap to it when the diagram would be wider.
    let target = match args.width.as_deref() {
        None => None,
        Some(raw) => match raw.trim().parse::<f64>() {
            Ok(w) if w > 0.0 => Some(w),
            _ => {
                return fail(
                    io,
                    "flowchart",
                    format!("--width must be a positive width in cm, got {}", error::py_repr(raw)),
                )
            }
        },
    };
    let source = match read_source(io, &args.file) {
        Ok(source) => source,
        Err(message) => return fail(io, "flowchart", message),
    };
    match crate::mermaid::flowchart_to_tikz_fit(&source, 1, target) {
        Ok(tikz) => {
            io.out(&tikz);
            io.out("\n");
            0
        }
        Err(e) => fail(io, "flowchart", e),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum ChartKind {
    Bar,
    Line,
}

fn cmd_chart(args: ChartArgs, kind: ChartKind, io: &mut dyn CliIo) -> i32 {
    let command = match kind {
        ChartKind::Bar => "barchart",
        ChartKind::Line => "lineplot",
    };
    if let Some(preset) = args.preset.as_deref() {
        if args.file.is_some() {
            return fail(io, command, "cannot use both FILE payload and --preset");
        }
        return match preset_tikz(preset, args.legend.as_deref(), args.width.as_deref(), io) {
            Ok(tikz) => {
                io.out(&tikz);
                io.out("\n");
                0
            }
            Err(message) => fail(io, command, message),
        };
    }
    let Some(file) = args.file.as_deref() else {
        return fail(io, command, "need FILE payload or --preset");
    };
    let raw = match read_source(io, file) {
        Ok(raw) => raw,
        Err(message) => return fail(io, command, message),
    };
    let payload: serde_json::Value = match serde_json::from_str(&raw) {
        Ok(value) => value,
        Err(e) => return fail(io, command, format!("bad JSON payload: {e}")),
    };
    if !payload.is_object() {
        return fail(io, command, "payload must be a JSON object");
    }
    let legend = args
        .legend
        .clone()
        .or_else(|| json_string(&payload, "legend"))
        .unwrap_or_else(|| "auto".to_string());
    let width_value = match args.width.clone() {
        Some(width) => serde_json::Value::String(width),
        None => payload
            .get("width")
            .cloned()
            .unwrap_or(serde_json::Value::Null),
    };
    let width = match plot_width(&width_value) {
        Ok(width) => width,
        Err(message) => return fail(io, command, message),
    };
    let legend = match crate::plot::LegendPos::parse(&legend) {
        Ok(legend) => legend,
        Err(e) => return fail(io, command, e),
    };
    let width = match width {
        Some(frac) => match crate::plot::PlotWidth::from_frac(frac) {
            Ok(width) => width,
            Err(e) => return fail(io, command, e),
        },
        None => crate::plot::PlotWidth::FILL,
    };
    let tikz = match kind {
        ChartKind::Bar => bar_chart(&payload, legend, width),
        ChartKind::Line => line_chart(&payload, legend, width),
    };
    match tikz {
        Ok(tikz) => {
            io.out(&tikz);
            io.out("\n");
            0
        }
        Err(message) => fail(io, command, message),
    }
}

fn bar_chart(
    payload: &serde_json::Value,
    legend: crate::plot::LegendPos,
    width: crate::plot::PlotWidth,
) -> Result<String, String> {
    let title = json_string(payload, "title").ok_or_else(|| missing_key("title"))?;
    let ylabel = json_string(payload, "ylabel").ok_or_else(|| missing_key("ylabel"))?;
    let log_y = payload
        .get("log_y")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let group_labels = json_strings(payload, "group_labels")?;
    let series_names = json_strings(payload, "series_names")?;
    let values = json_matrix(payload, "values")?;
    let mins = json_matrix(payload, "mins")?;
    let maxs = json_matrix(payload, "maxs")?;
    let refline = json_refline(payload)?;
    crate::plot::barchart(
        &title,
        &ylabel,
        log_y,
        &group_labels,
        &series_names,
        &values,
        &mins,
        &maxs,
        refline,
        legend,
        width,
    )
    .map_err(|e| e.to_string())
}

fn line_chart(
    payload: &serde_json::Value,
    legend: crate::plot::LegendPos,
    width: crate::plot::PlotWidth,
) -> Result<String, String> {
    let title = json_string(payload, "title").ok_or_else(|| missing_key("title"))?;
    let xlabel = json_string(payload, "xlabel").ok_or_else(|| missing_key("xlabel"))?;
    let ylabel = json_string(payload, "ylabel").ok_or_else(|| missing_key("ylabel"))?;
    let xs = json_numbers(payload, "xs")?;
    let names = json_strings(payload, "names")?;
    let yss = json_matrix(payload, "yss")?;
    let errs = json_matrix(payload, "errs")?;
    if names.len() != yss.len() || names.len() != errs.len() {
        return Err(format!(
            "lineplot: names/yss/errs length mismatch\nnames={} yss={} errs={}",
            names.len(),
            yss.len(),
            errs.len()
        ));
    }
    let series: Vec<(&str, Vec<f64>, Vec<f64>)> = names
        .iter()
        .zip(yss)
        .zip(errs)
        .map(|((name, ys), es)| (name.as_str(), ys, es))
        .collect();
    crate::plot::lineplot(&title, &xlabel, &ylabel, &xs, &series, legend, width)
        .map_err(|e| e.to_string())
}

fn missing_key(key: &str) -> String {
    format!("payload missing required key {}", error::py_repr(key))
}

fn json_string(payload: &serde_json::Value, key: &str) -> Option<String> {
    payload.get(key)?.as_str().map(str::to_string)
}

fn json_strings(payload: &serde_json::Value, key: &str) -> Result<Vec<String>, String> {
    let Some(items) = payload.get(key) else {
        return Err(missing_key(key));
    };
    let Some(items) = items.as_array() else {
        return Err(format!(
            "{} must be a JSON list of strings",
            error::py_repr(key)
        ));
    };
    items
        .iter()
        .map(|item| {
            item.as_str()
                .map(str::to_string)
                .ok_or_else(|| format!("{} must be a JSON list of strings", error::py_repr(key)))
        })
        .collect()
}

fn json_numbers(payload: &serde_json::Value, key: &str) -> Result<Vec<f64>, String> {
    let Some(items) = payload.get(key) else {
        return Err(missing_key(key));
    };
    let Some(items) = items.as_array() else {
        return Err(format!(
            "{} must be a JSON list of numbers",
            error::py_repr(key)
        ));
    };
    items
        .iter()
        .map(|item| {
            item.as_f64()
                .ok_or_else(|| format!("{} must be a JSON list of numbers", error::py_repr(key)))
        })
        .collect()
}

fn json_matrix(payload: &serde_json::Value, key: &str) -> Result<Vec<Vec<f64>>, String> {
    let Some(items) = payload.get(key) else {
        return Err(missing_key(key));
    };
    let Some(rows) = items.as_array() else {
        return Err(format!(
            "{} must be a JSON list of lists",
            error::py_repr(key)
        ));
    };
    rows.iter()
        .map(|row| {
            let Some(cells) = row.as_array() else {
                return Err(format!(
                    "{} must be a JSON list of lists",
                    error::py_repr(key)
                ));
            };
            cells
                .iter()
                .map(|cell| {
                    cell.as_f64()
                        .ok_or_else(|| format!("{} must be a JSON list of lists", error::py_repr(key)))
                })
                .collect()
        })
        .collect()
}

/// `refline` is `[x0, x1, y, label]`, or absent/empty for none.
fn json_refline(payload: &serde_json::Value) -> Result<Option<(f64, f64, f64, String)>, String> {
    let Some(value) = payload.get("refline") else {
        return Ok(None);
    };
    if value.is_null() {
        return Ok(None);
    }
    let Some(items) = value.as_array() else {
        return Err("refline must be [x0, x1, y, label]".to_string());
    };
    if items.is_empty() {
        return Ok(None);
    }
    let nums: Option<Vec<f64>> = items.iter().take(3).map(serde_json::Value::as_f64).collect();
    let (Some(nums), Some(label)) = (nums, items.get(3).and_then(serde_json::Value::as_str)) else {
        return Err("refline must be [x0, x1, y, label]".to_string());
    };
    Ok(Some((nums[0], nums[1], nums[2], label.to_string())))
}

/// `fill`/absent keeps the emitter default; else a `\linewidth`
/// fraction in `0.2..=1.0`. The range gate exists so a typo fails on
/// the surface the user typed it on — the emitters check it again.
fn plot_width(value: &serde_json::Value) -> Result<Option<f64>, String> {
    let bad = |shown: String| format!("width must be fill|0.2..1.0, got {shown}");
    match value {
        serde_json::Value::Null => Ok(None),
        serde_json::Value::String(text) => {
            let trimmed = text.trim().to_lowercase();
            if trimmed.is_empty() || trimmed == "fill" {
                return Ok(None);
            }
            let frac: f64 = trimmed.parse().map_err(|_| bad(error::py_repr(text)))?;
            if (0.2..=1.0).contains(&frac) {
                Ok(Some(frac))
            } else {
                Err(bad(error::py_repr(text)))
            }
        }
        other => {
            let Some(frac) = other.as_f64() else {
                return Err(bad(format!("{other}")));
            };
            if (0.2..=1.0).contains(&frac) {
                Ok(Some(frac))
            } else {
                Err(bad(format!("{frac}")))
            }
        }
    }
}

/// `--preset`: preset JSON (file or stdin) with `--legend`/`--width`
/// overriding its keys, rendered by `preset_to_tikz`.
fn preset_tikz(
    preset: &str,
    legend: Option<&str>,
    width: Option<&str>,
    io: &mut dyn CliIo,
) -> Result<String, String> {
    let raw = if preset == "-" {
        io.read_stdin()?
    } else {
        document::read_text(Path::new(preset)).map_err(|e| e.to_string())?
    };
    // N-3: JSON from a PowerShell pipe carries a leading U+FEFF, which
    // serde reports as "expected value at line 1 column 1".
    let raw = crate::unicode::strip_bom(&raw);
    let mut data: serde_json::Value =
        serde_json::from_str(raw).map_err(|e| format!("bad preset JSON: {e}"))?;
    let Some(map) = data.as_object_mut() else {
        return Err("preset must be a JSON object".to_string());
    };
    if let Some(legend) = legend {
        map.insert(
            "legend".to_string(),
            serde_json::Value::String(legend.to_string()),
        );
    }
    if let Some(width) = width {
        let value = serde_json::Value::String(width.to_string());
        match plot_width(&value)? {
            // `fill`: the emitter default, i.e. no key at all.
            None => {
                map.remove("width");
            }
            Some(frac) => {
                map.insert(
                    "width".to_string(),
                    serde_json::Number::from_f64(frac)
                        .map(serde_json::Value::Number)
                        .unwrap_or(serde_json::Value::Null),
                );
            }
        }
    }
    crate::preset::preset_to_tikz(&data.to_string()).map_err(|e| format!("preset {preset}: {e}"))
}

// ────────────────────────────────────────────────────────────────
// standalone
// ────────────────────────────────────────────────────────────────

fn cmd_standalone(args: StandaloneArgs, io: &mut dyn CliIo) -> i32 {
    let md = match read_source(io, &args.md) {
        Ok(md) => md,
        Err(message) => return fail(io, "standalone", message),
    };
    let fences: Vec<(String, String)> = crate::pipeline::extract_fences(&md)
        .into_iter()
        .filter(|(lang, _, _)| lang == "mermaid" || lang == "chart")
        .map(|(lang, _, body)| (lang, body))
        .collect();
    if fences.is_empty() {
        io.err("ikat standalone: no mermaid/chart fence found\n");
        return 1;
    }
    if fences.len() > 1 {
        io.err(&format!(
            "ikat standalone: {} mermaid/chart fences found, need exactly 1\n",
            fences.len()
        ));
        return 1;
    }
    let (lang, body) = &fences[0];
    let tikz = match crate::standalone::fence_to_tikz(lang, body) {
        Ok(tikz) => tikz,
        Err(message) => return fail(io, "standalone", message),
    };
    let out = PathBuf::from(args.out.unwrap_or_else(|| "fig.pdf".to_string()));
    let workdir = match out.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let pdf = match crate::standalone::compile_standalone(&tikz, &workdir, &args.engine) {
        Ok(pdf) => pdf,
        Err(failure) => return fail(io, "standalone", format!("compile failed: {failure}")),
    };
    if document::absolute(&pdf) != document::absolute(&out) {
        let _ = std::fs::remove_file(&out);
        if let Err(e) = std::fs::rename(&pdf, &out) {
            return fail(io, "standalone", HostError::io(&e, &out));
        }
    }
    io.out(&format!(
        "pdf: {} ({} bytes)\n",
        document::path_str(&out),
        file_size(&out)
    ));
    0
}

// ────────────────────────────────────────────────────────────────
// render / overview (stage P2 of docs/PLAN-RENDER.md)
// ────────────────────────────────────────────────────────────────

/// `render::RenderError`'s exit code: 1, with the `ValueError` half printed
/// bare (the other verbs' `fail_host` rule) and the `FileNotFoundError` /
/// `PdfiumNotFound` halves under the command's own name.
#[cfg(feature = "render")]
fn fail_render(io: &mut dyn CliIo, cmd: &str, error: render::RenderError) -> i32 {
    match error.kind() {
        error::ErrorKind::Data => fail_bare(io, error),
        _ => fail(io, cmd, error),
    }
}

/// `ikat render PDF`: one image file per selected page, one written path per
/// line on stdout.
#[cfg(feature = "render")]
fn cmd_render(args: RenderArgs, io: &mut dyn CliIo) -> i32 {
    let format = match render::Format::parse(&args.format) {
        Ok(format) => format,
        Err(message) => return fail_bare(io, message),
    };
    let pdf = Path::new(&args.pdf);
    let pages = match page_selection(args.pages.as_deref(), pdf, args.pdfium.as_deref()) {
        Ok(pages) => pages,
        Err(error) => return fail_render(io, "render", error),
    };
    let opts = render::RenderOpts {
        pages,
        format,
        // `--dpi`'s documented default is 150; `--width` replaces it (clap
        // has already rejected the pair, so only one can be set here).
        dpi: args.dpi.or(if args.width.is_some() {
            None
        } else {
            Some(DEFAULT_DPI)
        }),
        width: args.width,
        quality: args.quality,
        out_dir: args.out.map(PathBuf::from),
        pdfium: args.pdfium.map(PathBuf::from),
    };
    match render::render_pages(pdf, &opts) {
        Ok(written) => print_paths(io, &written),
        Err(error) => fail_render(io, "render", error),
    }
}

/// `ikat overview PDF`: the selected pages tiled onto overview sheets, one
/// written path per line on stdout.
#[cfg(feature = "render")]
fn cmd_overview(args: OverviewArgs, io: &mut dyn CliIo) -> i32 {
    let format = match render::Format::parse(&args.format) {
        Ok(format) => format,
        Err(message) => return fail_bare(io, message),
    };
    let background = match render::Background::parse(&args.background) {
        Ok(background) => background,
        Err(message) => return fail_bare(io, message),
    };
    let pdf = Path::new(&args.pdf);
    let pages = match page_selection(args.pages.as_deref(), pdf, args.pdfium.as_deref()) {
        Ok(pages) => pages,
        Err(error) => return fail_render(io, "overview", error),
    };
    let opts = render::OverviewOpts {
        pages,
        per_sheet: args.per_sheet,
        cols: args.cols,
        format,
        tile_width: args.tile_width,
        gap: args.gap,
        background,
        quality: args.quality,
        out: args.out.map(PathBuf::from),
        pdfium: args.pdfium.map(PathBuf::from),
    };
    match render::render_overview(pdf, &opts) {
        Ok(written) => print_paths(io, &written),
        Err(error) => fail_render(io, "overview", error),
    }
}

/// `--dpi`'s default, for both hosts (`docs/PLAN-RENDER.md` §2).
#[cfg(feature = "render")]
const DEFAULT_DPI: u32 = 150;

/// One written path per line, the way both verbs report.
#[cfg(feature = "render")]
fn print_paths(io: &mut dyn CliIo, written: &[PathBuf]) -> i32 {
    for path in written {
        io.out(&document::path_str(path));
        io.out("\n");
    }
    0
}

/// `--pages SPEC` resolved against the PDF's own page count. `None` and `all`
/// stay `None`, so the renderer picks every page (and reports a missing PDF
/// itself, before any spec could complain).
#[cfg(feature = "render")]
fn page_selection(
    spec: Option<&str>,
    pdf: &Path,
    pdfium: Option<&str>,
) -> Result<Option<Vec<u16>>, render::RenderError> {
    let Some(spec) = spec else {
        return Ok(None);
    };
    if spec.trim().eq_ignore_ascii_case("all") {
        return Ok(None);
    }
    let page_count = render::document_page_count(pdf, pdfium.map(Path::new), &[])?;
    render::parse_page_spec(spec, page_count)
        .map(Some)
        .map_err(render::RenderError::Data)
}

// ────────────────────────────────────────────────────────────────
// skills
// ────────────────────────────────────────────────────────────────

fn cmd_skills(command: SkillsCmd, io: &mut dyn CliIo) -> i32 {
    match command {
        SkillsCmd::List => {
            for name in crate::skills::skill_names() {
                match crate::skills::skill_description(&name) {
                    Ok(description) => io.out(&format!("{name}\n    {description}\n")),
                    Err(message) => return fail(io, "skills", message),
                }
            }
            io.out("Install with `ikat skills install`.\n");
            0
        }
        SkillsCmd::Show { name } => match crate::skills::skill_text(&name) {
            Ok(text) => {
                io.out(&text);
                0
            }
            Err(message) => fail(io, "skills", message),
        },
        SkillsCmd::Install {
            dest,
            project,
            skill,
            force,
        } => {
            if !dest.is_empty() && project {
                io.err("ikat skills: --dest and --project are mutually exclusive\n");
                return 1;
            }
            let targets: Vec<PathBuf> = if dest.is_empty() {
                io.skill_destinations(project)
            } else {
                dest.iter().map(PathBuf::from).collect()
            };
            let names = if skill.is_empty() {
                None
            } else {
                Some(skill.as_slice())
            };
            let mut results: Vec<crate::skills::InstallResult> = Vec::new();
            for target in &targets {
                match crate::skills::install(target, names, force) {
                    Ok(installed) => results.extend(installed),
                    Err(failure) => return fail(io, "skills", failure),
                }
            }
            for result in &results {
                io.out(&format!(
                    "{:<9} {}\n",
                    result.status,
                    document::path_str(&result.path)
                ));
            }
            let skipped = results.iter().filter(|r| r.status == "skipped").count();
            if skipped > 0 {
                io.out(&format!(
                    "{skipped} skill(s) already present; use --force to overwrite.\n"
                ));
            }
            0
        }
    }
}

// ────────────────────────────────────────────────────────────────
// help
// ────────────────────────────────────────────────────────────────

/// The agent-tool registry (`llm_tool_definitions()`), i.e. the MCP
/// tool surface as JSON: `src/registry.rs`, byte-identical to what
/// `ikat.registry.llm_tool_definitions()` dumps from Python.
pub fn tool_definitions_json() -> String {
    crate::registry::llm_tool_definitions_json()
}

fn cmd_help(args: HelpArgs, io: &mut dyn CliIo) -> i32 {
    if args.json {
        io.out(&tool_definitions_json());
        io.out("\n");
        return 0;
    }
    let mut root = Cli::command();
    // Propagate the binary name into the subcommands, so a rendered
    // subcommand help says `ikat build`, not `build`.
    root.build();
    let Some(name) = args.command.as_deref() else {
        io.out(&root.render_help().to_string());
        return 0;
    };
    let names: Vec<String> = root
        .get_subcommands()
        .map(|sub| sub.get_name().to_string())
        .collect();
    if !names.iter().any(|known| known == name) {
        let mut valid = names;
        valid.sort_unstable();
        io.err(&format!(
            "ikat help: unknown command {}; valid: {}\n",
            error::py_repr(name),
            valid.join(", ")
        ));
        return 1;
    }
    let rendered = root
        .get_subcommands_mut()
        .find(|sub| sub.get_name() == name)
        .map(|sub| sub.render_help().to_string());
    match rendered {
        Some(text) => {
            io.out(&text);
            0
        }
        None => 1,
    }
}

// ────────────────────────────────────────────────────────────────
// the argument tree as data (the Python replica, the drift tests)
// ────────────────────────────────────────────────────────────────

/// One command of the tree, in the shape `python/ikat/cli.py` needs to
/// rebuild its argparse view.
///
/// The Python module keeps `build_parser()` (the R0 fixture and the
/// skill drift tests read argparse internals), but it no longer
/// declares anything: this JSON is the same clap tree the binary parses
/// with, so a flag cannot exist in one host and not the other.
#[derive(serde::Serialize)]
struct SpecCommand {
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    help: Option<String>,
    positionals: Vec<SpecPositional>,
    options: Vec<SpecOption>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    subcommands: Vec<SpecCommand>,
}

#[derive(serde::Serialize)]
struct SpecPositional {
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    help: Option<String>,
    required: bool,
}

#[derive(serde::Serialize)]
struct SpecOption {
    long: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    metavar: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    help: Option<String>,
    /// `flag` (`store_true`), `value` (`store`) or `append`.
    kind: &'static str,
}

/// The whole tree as JSON, program name included.
pub fn spec_json() -> String {
    let root = Cli::command();
    let mut positionals = Vec::new();
    let mut options = Vec::new();
    for arg in root.get_arguments() {
        collect_arg(arg, &mut positionals, &mut options);
    }
    let spec = SpecCommand {
        name: "ikat".to_string(),
        help: root.get_about().map(|about| about.to_string()),
        positionals,
        options,
        subcommands: root.get_subcommands().map(spec_of).collect(),
    };
    serde_json::to_string(&spec).expect("the argument tree is plain data")
}

fn spec_of(command: &clap::Command) -> SpecCommand {
    let mut positionals = Vec::new();
    let mut options = Vec::new();
    for arg in command.get_arguments() {
        collect_arg(arg, &mut positionals, &mut options);
    }
    SpecCommand {
        name: command.get_name().to_string(),
        help: command.get_about().map(|about| about.to_string()),
        positionals,
        options,
        subcommands: command.get_subcommands().map(spec_of).collect(),
    }
}

fn collect_arg(
    arg: &clap::Arg,
    positionals: &mut Vec<SpecPositional>,
    options: &mut Vec<SpecOption>,
) {
    // clap's own `-h/--help` is argparse's too (argparse adds it), so
    // the replica lets argparse generate it rather than declaring it.
    match arg.get_action() {
        ArgAction::Help | ArgAction::HelpShort | ArgAction::HelpLong | ArgAction::Version => return,
        _ => {}
    }
    let long = arg.get_long().map(str::to_string);
    let help = arg.get_help().map(|help| help.to_string());
    match long {
        Some(long) => {
            let kind = match arg.get_action() {
                ArgAction::SetTrue | ArgAction::SetFalse | ArgAction::Count => "flag",
                ArgAction::Append => "append",
                _ => "value",
            };
            options.push(SpecOption {
                long,
                metavar: arg
                    .get_value_names()
                    .and_then(|names| names.first())
                    .map(|name| name.to_string()),
                help,
                kind,
            });
        }
        None => positionals.push(SpecPositional {
            name: arg.get_id().to_string(),
            help,
            required: arg.is_required_set(),
        }),
    }
}

// ────────────────────────────────────────────────────────────────
// Python-shaped JSON (the surfaces that always printed it)
// ────────────────────────────────────────────────────────────────

/// `json.dumps(value, indent=1)`: one space per level, `,` + newline
/// between items, `": "` after keys, and `ensure_ascii` escapes.
///
/// The input is *compact* JSON text and the output keeps its document
/// order, because Python's `json.dumps` never reordered anything: the
/// two surfaces that print this way (`ikat check`'s report and `ikat
/// layout --json`) must keep both the shape and the field order they
/// had before the port. A `serde_json::Value` round-trip would sort the
/// keys, so this walks the text instead.
pub fn py_json_indent1(compact: &str) -> String {
    let mut out = String::with_capacity(compact.len() + compact.len() / 2);
    let mut depth: usize = 0;
    let mut in_string = false;
    let mut escaped = false;
    let mut chars = compact.chars().peekable();
    while let Some(ch) = chars.next() {
        if in_string {
            if escaped {
                escaped = false;
                out.push(ch);
                continue;
            }
            match ch {
                '\\' => {
                    escaped = true;
                    out.push(ch);
                }
                '"' => {
                    in_string = false;
                    out.push(ch);
                }
                ch if !ch.is_ascii() || (ch as u32) < 0x20 => out.push_str(&py_json_escape(ch)),
                ch => out.push(ch),
            }
            continue;
        }
        match ch {
            '"' => {
                in_string = true;
                out.push(ch);
            }
            '{' | '[' => {
                let close = if ch == '{' { '}' } else { ']' };
                if chars.peek() == Some(&close) {
                    // `{}` / `[]`: Python keeps an empty container on
                    // one line.
                    out.push(ch);
                    out.push(close);
                    chars.next();
                } else {
                    depth += 1;
                    out.push(ch);
                    out.push('\n');
                    push_indent(&mut out, depth);
                }
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                out.push('\n');
                push_indent(&mut out, depth);
                out.push(ch);
            }
            ',' => {
                out.push(',');
                out.push('\n');
                push_indent(&mut out, depth);
            }
            ':' => out.push_str(": "),
            ch if ch.is_whitespace() => {}
            ch => out.push(ch),
        }
    }
    out
}

fn push_indent(out: &mut String, depth: usize) {
    for _ in 0..depth {
        out.push(' ');
    }
}

/// Python's `json` escape for one character (`ensure_ascii=True`):
/// control characters and everything above ASCII become `\uXXXX`,
/// astral planes as a surrogate pair.
fn py_json_escape(ch: char) -> String {
    match ch {
        '\u{8}' => "\\b".to_string(),
        '\u{c}' => "\\f".to_string(),
        '\n' => "\\n".to_string(),
        '\r' => "\\r".to_string(),
        '\t' => "\\t".to_string(),
        ch => {
            let code = ch as u32;
            if code > 0xffff {
                let value = code - 0x10000;
                let high = 0xd800 + (value >> 10);
                let low = 0xdc00 + (value & 0x3ff);
                format!("\\u{high:04x}\\u{low:04x}")
            } else {
                format!("\\u{code:04x}")
            }
        }
    }
}

// ────────────────────────────────────────────────────────────────
// tests
// ────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    struct Recorder {
        out: String,
        err: String,
        stdin: String,
        destinations: Vec<PathBuf>,
    }

    impl Recorder {
        fn new() -> Self {
            Self {
                out: String::new(),
                err: String::new(),
                stdin: String::new(),
                destinations: Vec::new(),
            }
        }
    }

    impl CliIo for Recorder {
        fn out(&mut self, text: &str) {
            self.out.push_str(text);
        }
        fn err(&mut self, text: &str) {
            self.err.push_str(text);
        }
        fn read_stdin(&mut self) -> Result<String, String> {
            Ok(self.stdin.clone())
        }
        fn skill_destinations(&mut self, _project: bool) -> Vec<PathBuf> {
            self.destinations.clone()
        }
    }

    fn run_args(args: &[&str]) -> (i32, Recorder) {
        let mut io = Recorder::new();
        let code = run_with(args.iter().map(|a| a.to_string()), &mut io);
        (code, io)
    }

    fn sandbox(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ikat-cli-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("sandbox");
        dir
    }

    #[test]
    fn bare_invocation_prints_help_and_exits_zero() {
        let (code, io) = run_args(&[]);
        assert_eq!(code, 0);
        assert!(
            io.out.contains("Weave Markdown into camera-ready LaTeX."),
            "{}",
            io.out
        );
        for command in ["build", "weave", "layout", "check", "skills", "help", "version"] {
            assert!(io.out.contains(command), "help never lists {command}");
        }
        assert!(io.err.is_empty());
    }

    #[test]
    fn a_usage_error_exits_two() {
        // argparse's code for a malformed command line.
        let (code, io) = run_args(&["nope"]);
        assert_eq!(code, 2);
        assert!(io.err.contains("nope"), "{}", io.err);
        assert!(io.out.is_empty());
    }

    #[test]
    fn every_verb_is_reachable_and_named() {
        let spec: serde_json::Value = serde_json::from_str(&spec_json()).unwrap();
        let names: Vec<&str> = spec["subcommands"]
            .as_array()
            .unwrap()
            .iter()
            .map(|sub| sub["name"].as_str().unwrap())
            .collect();
        let mut expected = vec![
            "build",
            "weave",
            "layout",
            "check",
            "templates",
            "template",
            "flowchart",
            "barchart",
            "lineplot",
            "standalone",
        ];
        // Stage P2 of `docs/PLAN-RENDER.md`: the pdfium verbs exist exactly
        // where the `render` feature does.
        #[cfg(feature = "render")]
        expected.extend(["render", "overview"]);
        expected.extend(["skeletons", "skeleton", "skills", "version", "help"]);
        // Stage R6: the Rust MCP server is a verb only in an `mcp` build
        // (the wheel's tree, i.e. the R0 `cli_help.txt` fixture, has no
        // `mcp`).
        #[cfg(feature = "mcp")]
        expected.push("mcp");
        assert_eq!(names, expected);
        let skills: Vec<&str> = spec["subcommands"]
            .as_array()
            .unwrap()
            .iter()
            .find(|sub| sub["name"] == "skills")
            .unwrap()["subcommands"]
            .as_array()
            .unwrap()
            .iter()
            .map(|sub| sub["name"].as_str().unwrap())
            .collect();
        assert_eq!(skills, vec!["list", "show", "install"]);
    }

    /// The Python replica is generated from this JSON: metavars,
    /// `store_true` flags, the `append` lists and the optional
    /// positional all have to survive the trip.
    #[test]
    fn the_tree_json_carries_metavars_flags_and_nargs() {
        let spec: serde_json::Value = serde_json::from_str(&spec_json()).unwrap();
        let commands = spec["subcommands"].as_array().unwrap();
        let find = |name: &str| -> serde_json::Value {
            commands
                .iter()
                .find(|sub| sub["name"] == name)
                .cloned()
                .unwrap_or_else(|| panic!("no {name} command"))
        };
        let build = find("build");
        assert_eq!(build["positionals"][0]["name"], "md");
        assert_eq!(build["positionals"][0]["required"], true);
        let option = |name: &str| -> serde_json::Value {
            build["options"]
                .as_array()
                .unwrap()
                .iter()
                .find(|option| option["long"] == name)
                .cloned()
                .unwrap_or_else(|| panic!("build has no --{name}: {build}"))
        };
        assert_eq!(option("author")["metavar"], "NAME");
        assert_eq!(option("author")["kind"], "append");
        assert_eq!(option("author-affil")["metavar"], "A:N[,N…]");
        assert_eq!(option("authors-max")["metavar"], "N");
        assert_eq!(option("no-pdf")["kind"], "flag");
        assert_eq!(option("bib-style")["metavar"], "BIB_STYLE");
        assert_eq!(option("engine")["help"], ENGINE_HELP);

        let barchart = find("barchart");
        assert_eq!(barchart["positionals"][0]["name"], "file");
        assert_eq!(barchart["positionals"][0]["required"], false);
        assert_eq!(barchart["options"][2]["long"], "width");
        assert_eq!(barchart["options"][2]["metavar"], "W");
    }

    #[test]
    fn author_affil_is_one_based_and_accumulates() {
        let mut spec = BuildSpec::default();
        apply_authors(
            &mut spec,
            &["A".to_string(), "B".to_string()],
            &["I1".to_string(), "I2".to_string()],
            &["1:1".to_string(), "2:1,2".to_string()],
            0,
        )
        .expect("valid marks");
        assert_eq!(spec.authors, vec!["A", "B"]);
        assert_eq!(spec.affiliations, vec!["I1", "I2"]);
        assert_eq!(spec.author_affils, vec![vec![0], vec![0, 1]]);
        assert_eq!(spec.authors_max, 0);
    }

    #[test]
    fn author_affil_rejects_a_malformed_pair_with_pythons_wording() {
        let mut spec = BuildSpec::default();
        let error = apply_authors(&mut spec, &[], &[], &["bad".to_string()], 0).unwrap_err();
        assert_eq!(
            error,
            "--author-affil wants 'AUTHOR:AFF[,AFF…]' (1-based), got 'bad'"
        );
        let error = apply_authors(&mut spec, &[], &[], &["0:1".to_string()], 0).unwrap_err();
        assert_eq!(error, "--author-affil author number must be >= 1, got '0:1'");
    }

    #[test]
    fn authors_max_must_not_be_negative() {
        let mut spec = BuildSpec::default();
        let error = apply_authors(&mut spec, &[], &[], &[], -1).unwrap_err();
        assert_eq!(error, "--authors-max must be >= 0, got -1");
    }

    #[test]
    fn a_bad_author_affil_exits_one_without_the_command_prefix() {
        // `cmd_build` printed this one itself: no `ikat build: `.
        let dir = sandbox("authors");
        let md = dir.join("d.md");
        std::fs::write(&md, "# T\n\nBody.\n").unwrap();
        let (code, io) = run_args(&[
            "build",
            md.to_str().unwrap(),
            "--author-affil",
            "bad",
            "--no-pdf",
        ]);
        assert_eq!(code, 1);
        assert_eq!(
            io.err,
            "--author-affil wants 'AUTHOR:AFF[,AFF…]' (1-based), got 'bad'\n"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn skills_install_gates_dest_against_project() {
        let (code, io) = run_args(&["skills", "install", "--dest", "/tmp/x", "--project"]);
        assert_eq!(code, 1);
        assert_eq!(
            io.err,
            "ikat skills: --dest and --project are mutually exclusive\n"
        );
    }

    #[test]
    fn skills_install_asks_the_host_for_destinations() {
        let dir = sandbox("skills");
        let mut io = Recorder::new();
        io.destinations = vec![dir.clone()];
        let code = run_with(["skills", "install"].iter().map(|a| a.to_string()), &mut io);
        assert_eq!(code, 0, "{}", io.err);
        assert_eq!(io.out.matches("installed ").count(), 4, "{}", io.out);
        assert!(dir.join("ikat").join("SKILL.md").is_file());
        // A re-run skips and prints the hint.
        let mut again = Recorder::new();
        again.destinations = vec![dir.clone()];
        let code = run_with(
            ["skills", "install"].iter().map(|a| a.to_string()),
            &mut again,
        );
        assert_eq!(code, 0);
        assert_eq!(again.out.matches("skipped ").count(), 4);
        assert!(again.out.contains("--force"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn skills_show_names_the_unknown_skill() {
        let (code, io) = run_args(&["skills", "show", "nope"]);
        assert_eq!(code, 1);
        assert!(
            io.err.starts_with("ikat skills: unknown skill"),
            "{}",
            io.err
        );
    }

    #[test]
    fn skills_list_names_every_pack() {
        let (code, io) = run_args(&["skills", "list"]);
        assert_eq!(code, 0);
        for name in ["ikat", "ikat-api", "ikat-cli", "ikat-mcp"] {
            assert!(io.out.contains(name), "{}", io.out);
        }
        assert!(io.out.ends_with("Install with `ikat skills install`.\n"));
    }

    #[test]
    fn plot_width_accepts_fill_and_the_range_only() {
        let fill = serde_json::Value::String("fill".to_string());
        assert_eq!(plot_width(&fill), Ok(None));
        assert_eq!(plot_width(&serde_json::Value::Null), Ok(None));
        let half = serde_json::Value::String("0.5".to_string());
        assert_eq!(plot_width(&half), Ok(Some(0.5)));
        let too_small = serde_json::Value::String("0.1".to_string());
        assert_eq!(
            plot_width(&too_small),
            Err("width must be fill|0.2..1.0, got '0.1'".to_string())
        );
    }

    #[test]
    fn version_prints_the_crate_version() {
        let (code, io) = run_args(&["version"]);
        assert_eq!(code, 0);
        assert_eq!(io.out, format!("{}\n", env!("CARGO_PKG_VERSION")));
    }

    #[test]
    fn help_lists_commands_and_explains_one() {
        let (code, io) = run_args(&["help"]);
        assert_eq!(code, 0);
        assert!(
            io.out.contains("md -> .tex -> .pdf in one go"),
            "{}",
            io.out
        );
        let (code, io) = run_args(&["help", "build"]);
        assert_eq!(code, 0);
        assert!(io.out.contains("--no-pdf"), "{}", io.out);
        let (code, io) = run_args(&["help", "nope"]);
        assert_eq!(code, 1);
        assert!(
            io.err.starts_with("ikat help: unknown command 'nope'; valid: "),
            "{}",
            io.err
        );
    }

    #[test]
    fn help_json_dumps_the_registry() {
        let (code, io) = run_args(&["help", "--json"]);
        assert_eq!(code, 0, "{}", io.err);
        assert_eq!(io.out, format!("{}\n", tool_definitions_json()));
        let defs: serde_json::Value = serde_json::from_str(&io.out).unwrap();
        assert_eq!(defs.as_array().unwrap().len(), 14);
    }

    #[test]
    fn template_verbs_read_the_shipped_library() {
        for verb in ["templates", "skeletons"] {
            let (code, io) = run_args(&[verb]);
            assert_eq!(code, 0, "{verb}: {}", io.err);
            assert!(!io.out.is_empty(), "{verb} listed nothing");
        }
        let (code, io) = run_args(&["template", "nope"]);
        assert_eq!(code, 1);
        assert!(io.err.starts_with("no ikat template 'nope'; have: ["));
        let (code, io) = run_args(&["template", "arxiv", "--show-preset"]);
        assert_eq!(code, 0, "{}", io.err);
        assert!(io.out.contains("\\documentclass[11pt]{article}"), "{}", io.out);
        assert!(io.out.contains("bib_style=IEEEtran"), "{}", io.out);
    }

    #[test]
    fn offline_builds_write_tex_without_a_pdf() {
        let dir = sandbox("build");
        let md = dir.join("d.md");
        std::fs::write(&md, "# T\n\n## 1. Sec\n\nBody text.\n").unwrap();
        let out = dir.join("out");
        let (code, io) = run_args(&[
            "build",
            md.to_str().unwrap(),
            "--outdir",
            out.to_str().unwrap(),
            "--no-pdf",
        ]);
        assert_eq!(code, 0, "{}", io.err);
        assert!(io.out.starts_with("tex: "), "{}", io.out);
        let tex = std::fs::read_to_string(out.join("d.tex")).unwrap();
        assert!(tex.contains("\\documentclass[conference]{IEEEtran}"), "{tex}");
        assert!(tex.contains("\\section{Sec}"), "{tex}");
        assert!(tex.contains("\\maketitle"), "{tex}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_input_exits_one_with_pythons_wording() {
        let (code, io) = run_args(&["weave", "no-such-file.md"]);
        assert_eq!(code, 1);
        assert!(
            io.err
                .ends_with("ikat weave: [Errno 2] No such file or directory: 'no-such-file.md'\n"),
            "{}",
            io.err
        );
    }

    #[test]
    fn bib_option_names_the_bibliography_and_stages_the_file() {
        // N-2: `--bib` used to filter the keyset only, so the `.tex`
        // kept naming `refs-paper`, nothing was copied next to it and
        // bibtex was skipped without a word.
        let dir = sandbox("bib");
        let md = dir.join("d.md");
        std::fs::write(&md, "# T\n\nBody [`k1`] here.\n").unwrap();
        let bib = dir.join("refs.bib");
        std::fs::write(&bib, "@article{k1,\n  title = {A}\n}\n").unwrap();
        let out = dir.join("out");
        let (code, io) = run_args(&[
            "build",
            md.to_str().unwrap(),
            "--bib",
            bib.to_str().unwrap(),
            "--outdir",
            out.to_str().unwrap(),
            "--no-pdf",
        ]);
        assert_eq!(code, 0, "{}", io.err);
        let tex = std::fs::read_to_string(out.join("d.tex")).unwrap();
        assert!(tex.contains("\\bibliography{refs}"), "{tex}");
        assert!(!tex.contains("refs-paper"), "{tex}");
        assert!(tex.contains("\\cite{k1}"), "{tex}");
        assert!(
            out.join("refs.bib").is_file(),
            "the .bib must reach the outdir where bibtex looks"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn weave_names_the_bibliography_too() {
        let dir = sandbox("weave-bib");
        let md = dir.join("d.md");
        std::fs::write(&md, "# T\n\nBody [`k1`] here.\n").unwrap();
        let bib = dir.join("refs.bib");
        std::fs::write(&bib, "@article{k1,\n  title = {A}\n}\n").unwrap();
        let (code, io) = run_args(&["weave", md.to_str().unwrap(), "--bib", bib.to_str().unwrap()]);
        assert_eq!(code, 0, "{}", io.err);
        assert!(io.out.contains("\\bibliography{refs}"), "{}", io.out);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_explicit_bib_name_wins_over_the_file_stem() {
        // The spec named its bibliography, so `--bib` only filters
        // keys; the file is staged under the name the `.tex` asks for.
        let dir = sandbox("bib-name");
        let md = dir.join("d.md");
        std::fs::write(&md, "# T\n\nBody [`k1`] here.\n").unwrap();
        let bib = dir.join("refs.bib");
        std::fs::write(&bib, "@article{k1,\n  title = {A}\n}\n").unwrap();
        let spec = dir.join("s.json");
        std::fs::write(&spec, "{\"bib_name\": \"refs-paper\"}").unwrap();
        let out = dir.join("out");
        let (code, io) = run_args(&[
            "build",
            md.to_str().unwrap(),
            "--spec",
            spec.to_str().unwrap(),
            "--bib",
            bib.to_str().unwrap(),
            "--outdir",
            out.to_str().unwrap(),
            "--no-pdf",
        ]);
        assert_eq!(code, 0, "{}", io.err);
        let tex = std::fs::read_to_string(out.join("d.tex")).unwrap();
        assert!(tex.contains("\\bibliography{refs-paper}"), "{tex}");
        assert!(
            out.join("refs-paper.bib").is_file(),
            "staged under \\bibliography's own name"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_leading_bom_is_stripped_from_every_text_input() {
        // N-3: PowerShell pipes write U+FEFF ahead of the payload.
        let dir = sandbox("bom");
        let md = dir.join("d.md");
        std::fs::write(&md, "\u{feff}# T\n\nBody.\n").unwrap();
        let out = dir.join("out");
        let (code, io) = run_args(&[
            "build",
            md.to_str().unwrap(),
            "--outdir",
            out.to_str().unwrap(),
            "--no-pdf",
        ]);
        assert_eq!(code, 0, "{}", io.err);
        let tex = std::fs::read_to_string(out.join("d.tex")).unwrap();
        assert!(tex.contains("\\title{T}"), "{tex}");

        let mut io = Recorder::new();
        io.stdin = "\u{feff}graph TD\na[x] --> b[y]\n".to_string();
        let code = run_with(["flowchart", "-"].iter().map(|a| a.to_string()), &mut io);
        assert_eq!(code, 0, "{}", io.err);
        assert!(io.out.contains("tikzpicture"), "{}", io.out);

        let mut io = Recorder::new();
        io.stdin = "\u{feff}{\"kind\": \"bar\", \"title\": \"t\", \"ylabel\": \"y\", \
                    \"group_labels\": [\"a\"], \"series_names\": [\"s\"], \
                    \"values\": [[1.0]], \"mins\": [[0.5]], \"maxs\": [[1.5]]}"
            .to_string();
        let code = run_with(["barchart", "--preset", "-"].iter().map(|a| a.to_string()), &mut io);
        assert_eq!(code, 0, "{}", io.err);
        assert!(io.out.contains("\\begin{axis}"), "{}", io.out);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn check_prints_python_shaped_json() {
        let dir = sandbox("check");
        let tex = dir.join("d.tex");
        std::fs::write(&tex, "\\documentclass{article}\\usepackage{pgfplots}\n").unwrap();
        let (code, io) = run_args(&["check", tex.to_str().unwrap()]);
        // No TeX on the test box means everything is unprobed, i.e. a
        // failure; the JSON shape is what this pins.
        assert!(code == 0 || code == 1);
        assert!(io.out.starts_with("{\n \"missing\": "), "{}", io.out);
        assert!(io.out.contains("\"unprobed\""), "{}", io.out);
        assert!(io.out.contains("\"ok\": "), "{}", io.out);
        assert!(!io.out.contains("\"needs\""), "{}", io.out);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn py_json_indent1_matches_pythons_dumps() {
        // Compact JSON in, `json.dumps(..., indent=1)` out: the
        // document order survives, empty containers stay inline, and
        // non-ASCII rides as an escape.
        let compact = r#"{"a": [], "b": ["x", "é"], "c": {"d": true}, "e": 1.5}"#;
        let expected = "{\n \"a\": [],\n \"b\": [\n  \"x\",\n  \"\\u00e9\"\n ],\n \"c\": {\n  \"d\": true\n },\n \"e\": 1.5\n}";
        assert_eq!(py_json_indent1(compact), expected);
    }

    #[test]
    fn flowchart_reads_stdin() {
        let mut io = Recorder::new();
        io.stdin = "graph TD\na[x]-->b[y]\n".to_string();
        let code = run_with(["flowchart", "-"].iter().map(|a| a.to_string()), &mut io);
        assert_eq!(code, 0, "{}", io.err);
        assert!(io.out.contains("\\begin{tikzpicture}"), "{}", io.out);
    }

    #[test]
    fn flowchart_width_wraps_labels_and_default_changes_nothing() {
        // The three-route review diagram, wide enough to need wrapping.
        fn run(width: Option<&str>) -> (i32, String, String) {
            let mut io = Recorder::new();
            io.stdin = "graph TD\nA[\"Enzyme activity assay routes\"] --> B[\"Spectrophotometric NADH coupling\"]\nA --> C[\"Radiolabel incorporation over time\"]\nA --> D[\"Fluorescent substrate cleavage\"]\n".to_string();
            let mut argv = vec!["flowchart".to_string(), "-".to_string()];
            if let Some(w) = width {
                argv.push("--width".to_string());
                argv.push(w.to_string());
            }
            let code = run_with(argv, &mut io);
            (code, io.out, io.err)
        }
        let (code, natural, err) = run(None);
        assert_eq!(code, 0, "{err}");
        assert!(!natural.contains("\\\\"), "no wrapping by default:\n{natural}");
        // `--width` wraps, and the labels really are TikZ line breaks.
        let (code, wrapped, err) = run(Some("17.8"));
        assert_eq!(code, 0, "{err}");
        assert!(wrapped.contains("Spectrophotometric\\\\NADH"), "{wrapped}");
        assert_ne!(wrapped, natural);
        // A budget the picture already meets is the natural picture.
        let (code, same, err) = run(Some("100"));
        assert_eq!(code, 0, "{err}");
        assert_eq!(same, natural, "a fitting picture is untouched");
        // A budget that is not a width is a named failure, not a panic.
        let (code, io) = run_args(&["flowchart", "x.mmd", "--width", "0"]);
        assert_eq!(code, 1);
        assert_eq!(
            io.err,
            "ikat flowchart: --width must be a positive width in cm, got '0'\n"
        );
    }

    #[test]
    fn chart_payload_and_preset_conflict_is_named() {
        let (code, io) = run_args(&["barchart", "x.json", "--preset", "y.json"]);
        assert_eq!(code, 1);
        assert!(io.err.contains("--preset"), "{}", io.err);
        let (code, io) = run_args(&["barchart"]);
        assert_eq!(code, 1);
        assert_eq!(io.err, "ikat barchart: need FILE payload or --preset\n");
    }

    #[test]
    fn standalone_needs_exactly_one_fence() {
        let mut io = Recorder::new();
        io.stdin = "# no fences here\n".to_string();
        let code = run_with(["standalone", "-"].iter().map(|a| a.to_string()), &mut io);
        assert_eq!(code, 1);
        assert_eq!(io.err, "ikat standalone: no mermaid/chart fence found\n");
    }

    // ── render / overview (stage P2 of docs/PLAN-RENDER.md) ────

    /// A directory under `%TEMP%` that removes itself: the tests P2 adds may
    /// not leave a tree behind.
    #[cfg(feature = "render")]
    struct TestDir(PathBuf);

    #[cfg(feature = "render")]
    impl TestDir {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("ikat-cli-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("sandbox");
            Self(dir)
        }
    }

    #[cfg(feature = "render")]
    impl std::ops::Deref for TestDir {
        type Target = Path;

        fn deref(&self) -> &Path {
            &self.0
        }
    }

    #[cfg(feature = "render")]
    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// The committed three-page fixture, as the CLI would be given it.
    #[cfg(feature = "render")]
    fn render_fixture() -> String {
        format!(
            "{}/tests/fixtures/render/three-pages.pdf",
            env!("CARGO_MANIFEST_DIR")
        )
    }

    /// The parsed command, without running it.
    #[cfg(feature = "render")]
    fn parse(args: &[&str]) -> Cmd {
        let argv: Vec<String> = std::iter::once("ikat".to_string())
            .chain(args.iter().map(|arg| arg.to_string()))
            .collect();
        Cli::try_parse_from(argv)
            .expect("the command line parses")
            .command
            .expect("a command")
    }

    #[cfg(feature = "render")]
    #[test]
    fn render_defaults_are_the_plans_default_column() {
        let Cmd::Render(args) = parse(&["render", "paper.pdf"]) else {
            panic!("`render` parsed as the wrong verb");
        };
        assert_eq!(args.pdf, "paper.pdf");
        assert_eq!(args.pages, None, "every page by default");
        assert_eq!(args.format, "png");
        assert_eq!(args.width, None);
        assert_eq!(args.quality, 90);
        assert_eq!(args.out, None, "<pdf dir>/<stem>-pages/ by default");
        assert_eq!(args.pdfium, None);
        // `--dpi` has no clap default: the dispatch applies the documented
        // 150, the library's own default.
        assert_eq!(args.dpi, None);
        assert_eq!(DEFAULT_DPI, render::RenderOpts::default().dpi.unwrap());
    }

    #[cfg(feature = "render")]
    #[test]
    fn overview_defaults_are_the_plans_default_column() {
        let Cmd::Overview(args) = parse(&["overview", "paper.pdf"]) else {
            panic!("`overview` parsed as the wrong verb");
        };
        assert_eq!(args.pages, None);
        assert_eq!(args.per_sheet, None, "all selected pages on one sheet");
        assert_eq!(args.cols, None);
        assert_eq!(args.format, "png");
        assert_eq!(args.tile_width, 400);
        assert_eq!(args.gap, 16);
        assert_eq!(args.background, "white");
        assert_eq!(args.quality, 90);
        assert_eq!(args.out, None);
        assert_eq!(args.pdfium, None);
    }

    #[cfg(feature = "render")]
    #[test]
    fn render_options_reach_the_librarys_own_vocabulary() {
        let Cmd::Render(args) = parse(&[
            "render",
            "paper.pdf",
            "--pages",
            "1,3-5",
            "--format",
            "webp",
            "--width",
            "600",
            "--quality",
            "80",
            "-o",
            "out",
            "--pdfium",
            "/opt/pdfium",
        ]) else {
            panic!("`render` parsed as the wrong verb");
        };
        assert_eq!(args.pages.as_deref(), Some("1,3-5"));
        assert_eq!(
            render::Format::parse(&args.format).unwrap(),
            render::Format::Webp
        );
        assert_eq!(args.width, Some(600));
        assert_eq!(args.quality, 80);
        assert_eq!(args.out.as_deref(), Some("out"));
        assert_eq!(args.pdfium.as_deref(), Some("/opt/pdfium"));
    }

    #[cfg(feature = "render")]
    #[test]
    fn dpi_and_width_conflict_on_the_command_line() {
        let argv: Vec<String> = ["ikat", "render", "paper.pdf", "--dpi", "200", "--width", "600"]
            .iter()
            .map(|arg| arg.to_string())
            .collect();
        let failure = Cli::try_parse_from(argv).expect_err("the pair must be rejected");
        assert_eq!(failure.kind(), clap::error::ErrorKind::ArgumentConflict);
        // The same pair through the entry point: argparse's exit code for a
        // malformed command line.
        let (code, io) = run_args(&["render", "paper.pdf", "--dpi", "200", "--width", "600"]);
        assert_eq!(code, 2);
        assert!(io.err.contains("--width"), "{}", io.err);
        assert!(io.out.is_empty());
    }

    #[cfg(feature = "render")]
    #[test]
    fn a_bad_page_spec_exits_one_with_the_plans_texts() {
        let fixture = render_fixture();
        for (spec, expected) in [
            ("x", "bad page spec 'x'"),
            ("5-3", "bad page range '5-3'"),
            ("12", "page 12 out of range: the PDF has 3 pages"),
            ("", "empty page selection"),
        ] {
            let (code, io) = run_args(&["render", &fixture, "--pages", spec]);
            assert_eq!(code, 1, "{spec}: {}", io.err);
            assert_eq!(io.err, format!("{expected}\n"), "{spec}");
            assert!(io.out.is_empty(), "{spec}");
        }
        // `overview` takes the same spec and the same wording.
        let (code, io) = run_args(&["overview", &fixture, "--pages", "9"]);
        assert_eq!(code, 1);
        assert_eq!(io.err, "page 9 out of range: the PDF has 3 pages\n");
    }

    #[cfg(feature = "render")]
    #[test]
    fn a_bad_format_or_background_exits_one() {
        let fixture = render_fixture();
        let (code, io) = run_args(&["render", &fixture, "--format", "gif"]);
        assert_eq!(code, 1);
        assert_eq!(io.err, "bad format 'gif': use png, webp, jpg or pdf\n");
        let (code, io) = run_args(&["overview", &fixture, "--background", "#12345"]);
        assert_eq!(code, 1);
        assert_eq!(
            io.err,
            "bad background '#12345': use white, transparent or #rrggbb\n"
        );
        // `--format pdf` is the overview's only: `render` says so and stops.
        let (code, io) = run_args(&["render", &fixture, "--format", "pdf"]);
        assert_eq!(code, 1);
        assert_eq!(io.err, "--format pdf is only available for overview\n");
    }

    #[cfg(feature = "render")]
    #[test]
    fn render_prints_one_written_path_per_line() {
        let dir = TestDir::new("render");
        let fixture = render_fixture();
        let out = dir.join("pages");
        let (code, io) = run_args(&[
            "render",
            &fixture,
            "--pages",
            "1,3",
            "-o",
            out.to_str().unwrap(),
        ]);
        assert_eq!(code, 0, "{}", io.err);
        assert!(io.err.is_empty(), "{}", io.err);
        let lines: Vec<&str> = io.out.lines().collect();
        assert_eq!(lines.len(), 2, "{}", io.out);
        assert!(lines[0].ends_with("three-pages-p1.png"), "{}", io.out);
        assert!(lines[1].ends_with("three-pages-p3.png"), "{}", io.out);
        for line in lines {
            assert!(Path::new(line).is_file(), "{line} was not written");
        }
    }

    #[cfg(feature = "render")]
    #[test]
    fn overview_per_sheet_writes_one_path_per_sheet() {
        let dir = TestDir::new("overview");
        let fixture = render_fixture();
        let out = dir.join("sheet.png");
        let (code, io) = run_args(&[
            "overview",
            &fixture,
            "--per-sheet",
            "2",
            "-o",
            out.to_str().unwrap(),
        ]);
        assert_eq!(code, 0, "{}", io.err);
        let names: Vec<String> = io
            .out
            .lines()
            .map(|line| {
                Path::new(line)
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(names, vec!["sheet-01.png", "sheet-02.png"]);
    }

    #[cfg(feature = "render")]
    #[test]
    fn a_missing_pdf_exits_one_for_both_verbs() {
        for verb in ["render", "overview"] {
            let (code, io) = run_args(&[verb, "no-such-file.pdf"]);
            assert_eq!(code, 1, "{verb}");
            assert_eq!(
                io.err,
                format!("ikat {verb}: no-such-file.pdf: no such file\n")
            );
            assert!(io.out.is_empty());
        }
    }
}
