//! PDF page export and overview sheets (`docs/PLAN-RENDER.md`).
//!
//! The library half of the two verbs, called by three surfaces that only
//! marshal arguments and paths:
//!
//! * [`render_pages`] — each selected page to one image file,
//!   `<stem>-p<NN>.<ext>`, `NN` zero-padded to the digit count of the PDF's
//!   own page count.
//! * [`render_overview`] — the selected pages tiled onto sheets, either as
//!   raster images (png/webp/jpg) or as a vector N-up PDF; `per_sheet` splits
//!   the selection into sheets of that many pages.
//! * the callers: `src/cli.rs` (`ikat render`, `ikat overview`) and
//!   `src/lib.rs` (the `_core` functions `python/ikat/render.py` wraps).
//!
//! Everything pdfium touches lives behind the `render` cargo feature
//! (`pdfium-render` with dynamic loading, plus the `image` encoders). The pure
//! parts — [`parse_page_spec`], [`RenderOpts`], [`OverviewOpts`], the
//! format/background parsers, the lookup order and the error texts — are
//! always compiled and tested, so the page-spec grammar is covered by a plain
//! `cargo test` with no pdfium on the machine.
//!
//! pdfium is a run-time dependency: [`locate_pdfium`] looks for it in the
//! order of `docs/PLAN-RENDER.md` §4 and the failure is
//! [`RenderError::PdfiumNotFound`], whose message lists every place that was
//! looked at. Loading it binds a process-wide handle (pdfium's own
//! `FPDF_InitLibrary` runs once), so the first call's library path decides the
//! library for the rest of the run and later calls reuse it.

// Parts of this module have no caller in every feature combination (a build
// with `render` but no `cli`/`python` still compiles the pure half for its
// tests), so the dead-code lint stays off here.
#![allow(dead_code)]

use std::fmt;
use std::path::{Path, PathBuf};

use crate::error::ErrorKind;

#[cfg(feature = "render")]
use std::sync::{Mutex, OnceLock};

#[cfg(feature = "render")]
use image::{ExtendedColorType, ImageEncoder, Rgba, RgbaImage};
#[cfg(feature = "render")]
use pdfium_render::prelude::*;

// ────────────────────────────────────────────────────────────────
// options: the shared vocabulary of the two verbs
// ────────────────────────────────────────────────────────────────

/// The message for a spec that selects nothing (`""`, `","`, `" "`).
const EMPTY_SELECTION: &str = "empty page selection";

/// `--format`: the three raster encoders and the vector PDF overview.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Png,
    Webp,
    /// JPEG, the only lossy one (`--quality`).
    Jpeg,
    /// Vector N-up PDF; overview only.
    Pdf,
}

impl Format {
    /// Parse `--format`. `jpeg` is accepted as an alias of `jpg`.
    pub fn parse(text: &str) -> Result<Self, String> {
        match text.trim().to_ascii_lowercase().as_str() {
            "png" => Ok(Self::Png),
            "webp" => Ok(Self::Webp),
            "jpg" | "jpeg" => Ok(Self::Jpeg),
            "pdf" => Ok(Self::Pdf),
            other => Err(format!("bad format '{other}': use png, webp, jpg or pdf")),
        }
    }

    /// The file extension, without the dot (`jpg`, never `jpeg`).
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Webp => "webp",
            Self::Jpeg => "jpg",
            Self::Pdf => "pdf",
        }
    }

    fn is_raster(self) -> bool {
        self != Self::Pdf
    }
}

/// `--background`: the sheet colour behind the tiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Background {
    White,
    /// Only meaningful for png/webp; the sheet's unpainted pixels keep alpha 0.
    Transparent,
    Rgb([u8; 3]),
}

impl Background {
    /// Parse `--background`: `white`, `transparent` or `#rrggbb` (the `#` is
    /// optional).
    pub fn parse(text: &str) -> Result<Self, String> {
        let lowered = text.trim().to_ascii_lowercase();
        match lowered.as_str() {
            "white" => Ok(Self::White),
            "transparent" => Ok(Self::Transparent),
            other => {
                let hex = other.strip_prefix('#').unwrap_or(other);
                if hex.len() == 6 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                    let channel = |start: usize| u8::from_str_radix(&hex[start..start + 2], 16);
                    if let (Ok(r), Ok(g), Ok(b)) = (channel(0), channel(2), channel(4)) {
                        return Ok(Self::Rgb([r, g, b]));
                    }
                }
                Err(format!(
                    "bad background '{}': use white, transparent or #rrggbb",
                    text.trim()
                ))
            }
        }
    }
}

/// `ikat render`'s options; `Default` is the documented default column of
/// `docs/PLAN-RENDER.md` §2 (png, 150 dpi, quality 90, all pages).
///
/// `dpi` and `width` are mutually exclusive: `dpi` starts out set, so a fixed
/// pixel width means `opts.dpi = None; opts.width = Some(px)`.
#[derive(Debug, Clone, PartialEq)]
pub struct RenderOpts {
    /// 1-based page numbers in output order; `None` (or empty) means all pages.
    pub pages: Option<Vec<u16>>,
    pub format: Format,
    /// Raster resolution. Ignored when `width` is set.
    pub dpi: Option<u32>,
    /// Fixed pixel width; the height keeps the page's aspect ratio.
    pub width: Option<u32>,
    /// JPEG quality, 1-100.
    pub quality: u8,
    /// Output directory; `None` means `<pdf dir>/<stem>-pages/`.
    pub out_dir: Option<PathBuf>,
    /// pdfium library file or directory; `None` means the lookup of §4.
    pub pdfium: Option<PathBuf>,
}

impl Default for RenderOpts {
    fn default() -> Self {
        Self {
            pages: None,
            format: Format::Png,
            dpi: Some(150),
            width: None,
            quality: 90,
            out_dir: None,
            pdfium: None,
        }
    }
}

/// `ikat overview`'s options; `Default` is the documented default column of
/// `docs/PLAN-RENDER.md` §2 (png, 400 px tiles, 16 px gap, white, quality 90,
/// every selected page on one sheet).
#[derive(Debug, Clone, PartialEq)]
pub struct OverviewOpts {
    /// 1-based page numbers in tile order; `None` (or empty) means all pages.
    pub pages: Option<Vec<u16>>,
    /// Pages per sheet; `None` means all selected pages on one sheet.
    pub per_sheet: Option<u16>,
    /// Columns per sheet; `None` means `ceil(sqrt(per_sheet))`.
    pub cols: Option<u16>,
    pub format: Format,
    /// Width of one page tile, in pixels.
    pub tile_width: u32,
    /// Gap between tiles and around the border, in pixels (pt for PDF).
    pub gap: u32,
    pub background: Background,
    /// JPEG quality, 1-100.
    pub quality: u8,
    /// Output file; `None` means `<pdf dir>/<stem>-overview.<ext>`.
    pub out: Option<PathBuf>,
    /// pdfium library file or directory; `None` means the lookup of §4.
    pub pdfium: Option<PathBuf>,
}

impl Default for OverviewOpts {
    fn default() -> Self {
        Self {
            pages: None,
            per_sheet: None,
            cols: None,
            format: Format::Png,
            tile_width: 400,
            gap: 16,
            background: Background::White,
            quality: 90,
            out: None,
            pdfium: None,
        }
    }
}

// ────────────────────────────────────────────────────────────────
// the page spec (pure, always compiled)
// ────────────────────────────────────────────────────────────────

/// Parse a `--pages` spec into 1-based page numbers, in the order given.
///
/// Forms: `N`, `N-M`, `N-` (to the last page), `-M` (from page 1), `all`;
/// comma-separated, whitespace around items ignored, duplicates kept (an
/// overview may repeat a page) and rendered twice.
///
/// Errors, one message each: `page 12 out of range: the PDF has 9 pages`,
/// `bad page range '5-3'`, `bad page spec 'x'`, `empty page selection`.
pub fn parse_page_spec(spec: &str, page_count: u16) -> Result<Vec<u16>, String> {
    if spec.trim().eq_ignore_ascii_case("all") {
        return all_pages(page_count);
    }

    let mut pages = Vec::new();
    for item in spec.split(',') {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        pages.extend(parse_page_item(item, page_count)?);
    }

    if pages.is_empty() {
        return Err(EMPTY_SELECTION.to_string());
    }
    Ok(pages)
}

fn all_pages(page_count: u16) -> Result<Vec<u16>, String> {
    if page_count == 0 {
        return Err(EMPTY_SELECTION.to_string());
    }
    Ok((1..=page_count).collect())
}

fn parse_page_item(item: &str, page_count: u16) -> Result<Vec<u16>, String> {
    let Some((start, end)) = item.split_once('-') else {
        let page = page_number(item, item)?;
        check_range(page, page_count)?;
        return Ok(vec![page as u16]);
    };

    // `-M` starts at page 1, `N-` ends at the last page.
    let start = match start.trim() {
        "" => 1,
        text => page_number(text, item)?,
    };
    let end = match end.trim() {
        "" => page_count as u32,
        text => page_number(text, item)?,
    };

    if start > end {
        return Err(format!("bad page range '{item}'"));
    }
    check_range(start, page_count)?;
    check_range(end, page_count)?;
    Ok((start..=end).map(|page| page as u16).collect())
}

/// One side of a range: digits only, so `+1`, `1.5` and the `2-3` of `1-2-3`
/// fail instead of being half-accepted by `str::parse`.
fn page_number(text: &str, item: &str) -> Result<u32, String> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!("bad page spec '{item}'"));
    }
    // A number too big for u32 is out of range of any PDF; saturate so the
    // caller reports the range error rather than the grammar one.
    Ok(text.parse::<u32>().unwrap_or(u32::MAX))
}

fn check_range(page: u32, page_count: u16) -> Result<(), String> {
    if page < 1 || page > page_count as u32 {
        return Err(out_of_range(page, page_count));
    }
    Ok(())
}

fn out_of_range(page: u32, page_count: u16) -> String {
    format!("page {page} out of range: the PDF has {page_count} pages")
}

// ────────────────────────────────────────────────────────────────
// errors
// ────────────────────────────────────────────────────────────────

/// What can go wrong rendering pages, and the Python class each case becomes
/// (stage P2 raises them; the mapping lives in [`RenderError::kind`] so the
/// class is a property of the failure, like [`crate::error::ErrorKind`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenderError {
    /// Bad input: page spec, option combination, quality.
    Data(String),
    /// The PDF is not there.
    Missing(String),
    /// Host I/O while creating the output directory or writing a file.
    Io(String),
    /// pdfium is missing or could not be loaded.
    PdfiumNotFound(String),
    /// pdfium accepted the library but failed to render or save.
    Pdfium(String),
}

impl RenderError {
    /// The [`ErrorKind`] this failure becomes: `Data` → `ValueError`,
    /// `NotFound` → `FileNotFoundError`, `Pdfium` → `PdfiumNotFound`
    /// (`RuntimeError`), I/O → `OSError`.
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::Data(_) => ErrorKind::Data,
            Self::Missing(_) => ErrorKind::NotFound,
            Self::Io(_) => ErrorKind::Io,
            Self::PdfiumNotFound(_) | Self::Pdfium(_) => ErrorKind::Pdfium,
        }
    }

    /// The message without the variant, for `Display` and the Python layer.
    pub fn message(&self) -> &str {
        match self {
            Self::Data(message)
            | Self::Missing(message)
            | Self::Io(message)
            | Self::PdfiumNotFound(message)
            | Self::Pdfium(message) => message,
        }
    }
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for RenderError {}

// ────────────────────────────────────────────────────────────────
// finding pdfium (docs/PLAN-RENDER.md §4)
// ────────────────────────────────────────────────────────────────

/// The directory name `scripts/fetch_pdfium.py` uses for this build target.
pub const fn platform_dir() -> &'static str {
    if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        "win-x64"
    } else if cfg!(all(target_os = "windows", target_arch = "aarch64")) {
        "win-arm64"
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        "linux-x64"
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        "linux-arm64"
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        "mac-x64"
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        "mac-arm64"
    } else {
        "unsupported"
    }
}

/// The library's file name on this platform, the same one
/// `scripts/fetch_pdfium.py` writes: `pdfium.dll`, `libpdfium.so`,
/// `libpdfium.dylib`.
pub const fn library_file_name() -> &'static str {
    if cfg!(windows) {
        "pdfium.dll"
    } else if cfg!(target_os = "macos") {
        "libpdfium.dylib"
    } else {
        "libpdfium.so"
    }
}

/// Everything the lookup consults, as data, so the order is testable with
/// fake directories instead of the host's real layout.
///
/// There is deliberately **no current-directory field and no ancestor walk**:
/// `ikat render x.pdf` in an untrusted directory (a downloaded repo or
/// archive) must never load a `pdfium.dll` that directory happens to hold.
/// `vendor/pdfium/<platform>/` is a *debug-build* convenience that names one
/// fixed directory, and never a filesystem neighbourhood
/// (CWE-427, untrusted search path).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LookupInputs {
    /// 1. `--pdfium` / `pdfium=`: a library file or a directory holding it.
    pub explicit: Option<PathBuf>,
    /// 2. `IKAT_PDFIUM`: a library file or a directory holding it.
    pub env: Option<PathBuf>,
    /// 3. The running executable's directory (the release zip, an install).
    pub exe_dir: Option<PathBuf>,
    /// 4. Extra directories, in order: the installed `ikat` package
    ///    directory the Python layer passes, plus anything else.
    pub extra_dirs: Vec<PathBuf>,
    /// 5. Debug builds only: the source checkout's
    ///    `<CARGO_MANIFEST_DIR>/vendor/pdfium/<platform>/`, that one directory.
    pub dev_vendor: Option<PathBuf>,
}

impl LookupInputs {
    /// The real inputs of this process. `explicit` is the caller's option;
    /// `extra_dirs` is the installed `ikat` package directory (empty from the
    /// native binary, which is covered by `exe_dir`).
    pub fn from_environment(explicit: Option<&Path>, extra_dirs: &[&Path]) -> Self {
        Self {
            explicit: explicit.map(Path::to_path_buf),
            env: std::env::var_os("IKAT_PDFIUM")
                .map(PathBuf::from)
                .filter(|path| !path.as_os_str().is_empty()),
            exe_dir: std::env::current_exe()
                .ok()
                .and_then(|exe| exe.parent().map(Path::to_path_buf)),
            extra_dirs: extra_dirs.iter().map(|dir| dir.to_path_buf()).collect(),
            dev_vendor: dev_vendor_dir().filter(|dir| dir.is_dir()),
        }
    }
}

/// `<CARGO_MANIFEST_DIR>/vendor/pdfium/<platform>/` in a **debug** build: the
/// one convenience a source checkout gets, so `cargo test` and a debug
/// `maturin develop` find what `scripts/fetch_pdfium.py` downloaded.
///
/// Release builds compile the path out entirely: a build machine's directory
/// is not a place a user's process should load code from.
#[cfg(debug_assertions)]
fn dev_vendor_dir() -> Option<PathBuf> {
    option_env!("CARGO_MANIFEST_DIR").map(|manifest| {
        Path::new(manifest)
            .join("vendor")
            .join("pdfium")
            .join(platform_dir())
    })
}

/// Release builds have no step 5 at all, baked path or not.
#[cfg(not(debug_assertions))]
fn dev_vendor_dir() -> Option<PathBuf> {
    None
}

/// The places to look, in order, each a library file or a directory.
pub fn search_paths(inputs: &LookupInputs) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for candidate in [&inputs.explicit, &inputs.env, &inputs.exe_dir]
        .into_iter()
        .flatten()
    {
        paths.push(candidate.clone());
    }
    paths.extend(inputs.extra_dirs.iter().cloned());
    paths.extend(inputs.dev_vendor.iter().cloned());
    paths
}

/// Resolve one candidate: a library file, or the library file inside a
/// directory.
pub fn library_at(candidate: &Path) -> Option<PathBuf> {
    if candidate.is_file() {
        return Some(candidate.to_path_buf());
    }
    let file = candidate.join(library_file_name());
    file.is_file().then_some(file)
}

/// The first library file among the candidates of [`search_paths`], plus every
/// candidate looked at (the second value feeds the error message).
pub fn find_library(inputs: &LookupInputs) -> (Option<PathBuf>, Vec<PathBuf>) {
    let searched = search_paths(inputs);
    for candidate in &searched {
        if let Some(found) = library_at(candidate) {
            return (Some(found), searched);
        }
    }
    (None, searched)
}

/// Where the library came from: a file, or pdfium's own system-path lookup
/// (`Pdfium::bind_to_system_library`), which has no path to name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PdfiumSource {
    Library(PathBuf),
    System,
}

/// Whether this build may fall back to pdfium-render's own system search.
///
/// Linux only: a distro's `libpdfium.so` that ikat cannot name a path for is
/// the normal case there, and the dynamic loader's search never includes the
/// working directory. Windows' `LoadLibrary` order *does* include it (DLL
/// planting) and macOS' `dlopen` of a bare leaf name has fallback
/// directories, so both fail with [`RenderError::PdfiumNotFound`] instead.
pub const SYSTEM_FALLBACK: bool = cfg!(target_os = "linux");

/// The §4 lookup: the five places in order, plus pdfium's own system search on
/// Linux when no candidate held a library.
pub fn locate_pdfium(
    explicit: Option<&Path>,
    extra_dirs: &[&Path],
) -> Result<PdfiumSource, RenderError> {
    locate_pdfium_with(
        &LookupInputs::from_environment(explicit, extra_dirs),
        SYSTEM_FALLBACK,
    )
}

/// [`locate_pdfium`] over explicit inputs, so tests can drive the order with
/// fake directories and switch the system fallback off.
pub fn locate_pdfium_with(
    inputs: &LookupInputs,
    system_fallback: bool,
) -> Result<PdfiumSource, RenderError> {
    let (found, searched) = find_library(inputs);
    match found {
        Some(path) => Ok(PdfiumSource::Library(path)),
        None if system_fallback => Ok(PdfiumSource::System),
        None => Err(RenderError::PdfiumNotFound(not_found_message(&searched))),
    }
}

/// The `PdfiumNotFound` text: the places actually searched (pdfium's own
/// system search only where it is attempted), then how to fix it.
pub fn not_found_message(searched: &[PathBuf]) -> String {
    let mut places: Vec<String> = searched
        .iter()
        .map(|path| path.display().to_string())
        .collect();
    if SYSTEM_FALLBACK {
        places.push("the system library path".to_string());
    }
    format!(
        "pdfium library not found (looked in: {}); set IKAT_PDFIUM or pass --pdfium; \
         in a source checkout run `python scripts/fetch_pdfium.py` and set IKAT_PDFIUM \
         to vendor/pdfium/{}, or `python scripts/fetch_pdfium.py --dest python/ikat` \
         for an editable install",
        places.join(", "),
        platform_dir()
    )
}

// ────────────────────────────────────────────────────────────────
// file names
// ────────────────────────────────────────────────────────────────

/// `<stem>-p<NN>.<ext>`, `NN` zero-padded to the digit count of `page_count`
/// (`paper-p01.png` … `paper-p12.png`).
pub fn page_file_name(stem: &str, page: u16, page_count: u16, format: Format) -> String {
    format!(
        "{stem}-p{page:0width$}.{extension}",
        width = digits(page_count),
        extension = format.extension()
    )
}

/// `base`'s stem with `-<NN>` appended, always at least two digits (`-01`,
/// `-02`), then the digit count of `count`. The extension is kept, so
/// `paper-overview.webp` becomes `paper-overview-01.webp`.
pub fn numbered_file_name(base: &Path, number: u16, count: u16) -> PathBuf {
    let stem = base
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| "overview".to_string());
    let width = digits(count).max(2);
    let name = match base.extension() {
        Some(extension) => format!(
            "{stem}-{number:0width$}.{}",
            extension.to_string_lossy()
        ),
        None => format!("{stem}-{number:0width$}"),
    };
    match base.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(name),
        _ => PathBuf::from(name),
    }
}

fn digits(count: u16) -> usize {
    count.max(1).to_string().len()
}

fn stem_of(pdf: &Path) -> String {
    pdf.file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| "document".to_string())
}

fn default_out_dir(pdf: &Path) -> PathBuf {
    let parent = pdf.parent().unwrap_or_else(|| Path::new(""));
    parent.join(format!("{}-pages", stem_of(pdf)))
}

fn default_overview_out(pdf: &Path, format: Format) -> PathBuf {
    let parent = pdf.parent().unwrap_or_else(|| Path::new(""));
    parent.join(format!("{}-overview.{}", stem_of(pdf), format.extension()))
}

// ────────────────────────────────────────────────────────────────
// the pdfium handle
// ────────────────────────────────────────────────────────────────

#[cfg(feature = "render")]
static PDFIUM: OnceLock<Pdfium> = OnceLock::new();
#[cfg(feature = "render")]
static PDFIUM_LOCK: Mutex<()> = Mutex::new(());
#[cfg(feature = "render")]
static PDFIUM_ERROR: OnceLock<RenderError> = OnceLock::new();

/// The process-wide pdfium handle, bound on first use.
///
/// `extra_dirs` joins the lookup between `IKAT_PDFIUM` and the running
/// executable's directory (§4 step 4); the process binds once, so only the
/// first call's directories can decide which library the rest of the run uses.
#[cfg(feature = "render")]
fn pdfium(explicit: Option<&Path>, extra_dirs: &[&Path]) -> Result<&'static Pdfium, RenderError> {
    if let Some(instance) = PDFIUM.get() {
        return Ok(instance);
    }

    // pdfium's library initialisation is global; two threads reaching the
    // first call together would both try to bind and the second would get
    // `PdfiumLibraryBindingsAlreadyInitialized`.
    let _guard = PDFIUM_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());

    if let Some(instance) = PDFIUM.get() {
        return Ok(instance);
    }
    if let Some(error) = PDFIUM_ERROR.get() {
        return Err(error.clone());
    }

    match bind_pdfium(explicit, extra_dirs) {
        Ok(instance) => Ok(PDFIUM.get_or_init(|| instance)),
        Err(error) => Err(PDFIUM_ERROR.get_or_init(|| error).clone()),
    }
}

#[cfg(feature = "render")]
fn bind_pdfium(explicit: Option<&Path>, extra_dirs: &[&Path]) -> Result<Pdfium, RenderError> {
    let inputs = LookupInputs::from_environment(explicit, extra_dirs);
    let (found, searched) = find_library(&inputs);

    let bindings = match &found {
        Some(path) => Pdfium::bind_to_library(path).map_err(|error| {
            RenderError::Pdfium(format!(
                "pdfium at {} could not be loaded: {error}",
                path.display()
            ))
        })?,
        // Linux only: the loader's own search is safe there and a distro
        // package is the normal case. Windows/macOS stop here (CWE-427).
        None if SYSTEM_FALLBACK => Pdfium::bind_to_system_library()
            .map_err(|_| RenderError::PdfiumNotFound(not_found_message(&searched)))?,
        None => return Err(RenderError::PdfiumNotFound(not_found_message(&searched))),
    };

    Ok(Pdfium::new(bindings))
}

// ────────────────────────────────────────────────────────────────
// rendering
// ────────────────────────────────────────────────────────────────

/// One image file per selected page, in selection order.
///
/// Files are `<stem>-p<NN>.<ext>` in `opts.out_dir` (created; default
/// `<pdf dir>/<stem>-pages/`). Raster resolution comes from `dpi`, or from
/// `width` with the height keeping the page's aspect ratio.
#[cfg(feature = "render")]
pub fn render_pages(pdf: &Path, opts: &RenderOpts) -> Result<Vec<PathBuf>, RenderError> {
    render_pages_with(pdf, opts, &[])
}

/// [`render_pages`] with directories the pdfium lookup checks before the
/// debug-only source-checkout step (§4 step 4): the Python layer passes the
/// installed `ikat` package directory, which is where a wheel keeps the
/// library it bundles. Only the first call's directories count — the binding
/// is process-wide.
#[cfg(feature = "render")]
pub fn render_pages_with(
    pdf: &Path,
    opts: &RenderOpts,
    extra_dirs: &[&Path],
) -> Result<Vec<PathBuf>, RenderError> {
    if opts.format == Format::Pdf {
        return Err(RenderError::Data(
            "--format pdf is only available for overview".to_string(),
        ));
    }
    check_quality(opts.quality, opts.format)?;
    resolution(opts)?;

    let pdfium = pdfium(opts.pdfium.as_deref(), extra_dirs)?;
    let document = load(pdfium, pdf)?;
    let page_count = page_count_of(&document);
    let pages = select_pages(&document, opts.pages.as_deref())?;

    let out_dir = match &opts.out_dir {
        Some(dir) => dir.clone(),
        None => default_out_dir(pdf),
    };
    create_dir(&out_dir)?;

    let stem = stem_of(pdf);
    let mut written = Vec::with_capacity(pages.len());
    for number in pages {
        let page = document.pages().get(page_index(number)).map_err(|error| {
            RenderError::Pdfium(format!("page {number} could not be opened: {error}"))
        })?;
        let (width, height) = page_pixels(&page, opts)?;

        // Pages exported on their own get the paper they would print on.
        let config = PdfRenderConfig::new()
            .set_target_size(width as i32, height as i32)
            .set_clear_color(PdfColor::WHITE);
        let bitmap = page.render_with_config(&config).map_err(|error| {
            RenderError::Pdfium(format!("page {number} could not be rendered: {error}"))
        })?;
        let canvas = bitmap_to_canvas(bitmap, width, height, number)?;
        let bytes = encode(&canvas, opts.format, opts.quality)?;

        let path = out_dir.join(page_file_name(&stem, number, page_count, opts.format));
        write(&path, &bytes)?;
        written.push(path);
    }
    Ok(written)
}

/// Tiles the selected pages onto overview sheets — raster png/webp/jpg, or one
/// vector N-up PDF page per sheet.
///
/// With several sheets the raster stem gains `-01`, `-02`, …; a PDF overview
/// is always one file. All sheets share one size, so a partly empty last sheet
/// is not shrunk.
#[cfg(feature = "render")]
pub fn render_overview(pdf: &Path, opts: &OverviewOpts) -> Result<Vec<PathBuf>, RenderError> {
    render_overview_with(pdf, opts, &[])
}

/// [`render_overview`] with extra pdfium search directories, like
/// [`render_pages_with`].
#[cfg(feature = "render")]
pub fn render_overview_with(
    pdf: &Path,
    opts: &OverviewOpts,
    extra_dirs: &[&Path],
) -> Result<Vec<PathBuf>, RenderError> {
    check_quality(opts.quality, opts.format)?;
    if opts.background == Background::Transparent && !opts.format.is_raster() {
        return Err(RenderError::Data(
            "transparent background needs --format png or webp".to_string(),
        ));
    }
    if opts.tile_width == 0 {
        return Err(RenderError::Data(
            "--tile-width must be at least 1".to_string(),
        ));
    }
    if opts.cols == Some(0) {
        return Err(RenderError::Data("--cols must be at least 1".to_string()));
    }
    if opts.per_sheet == Some(0) {
        return Err(RenderError::Data(
            "--per-sheet must be at least 1".to_string(),
        ));
    }

    let pdfium = pdfium(opts.pdfium.as_deref(), extra_dirs)?;
    let document = load(pdfium, pdf)?;
    let pages = select_pages(&document, opts.pages.as_deref())?;

    let per_sheet = opts.per_sheet.unwrap_or(pages.len() as u16) as usize;
    let sheets: Vec<Vec<u16>> = pages.chunks(per_sheet).map(<[u16]>::to_vec).collect();
    let cols = opts.cols.unwrap_or_else(|| default_cols(per_sheet as u16));
    let rows = (per_sheet as u16).div_ceil(cols.max(1));

    match opts.format {
        Format::Pdf => overview_pdf(pdf, &document, &sheets, cols, rows, opts, extra_dirs),
        format => overview_raster(pdf, &document, &sheets, cols, rows, format, opts),
    }
}

/// `ceil(sqrt(per_sheet))` — a squarish grid, 4 pages → 2×2, 3 → 2×2 with one
/// blank cell.
fn default_cols(per_sheet: u16) -> u16 {
    let cols = (per_sheet as f64).sqrt().ceil() as u16;
    cols.max(1)
}

/// The PDF's page count, as pdfium sees it: what a `--pages` spec with an open
/// end (`8-`, `-3`, `all`) needs before anything is rendered, since
/// [`parse_page_spec`] takes a count rather than a document.
///
/// Same failures as [`render_pages`]: a missing PDF is `Missing`, a missing
/// library is `PdfiumNotFound`.
#[cfg(feature = "render")]
pub fn document_page_count(
    pdf: &Path,
    pdfium_path: Option<&Path>,
    extra_dirs: &[&Path],
) -> Result<u16, RenderError> {
    let pdfium = pdfium(pdfium_path, extra_dirs)?;
    let document = load(pdfium, pdf)?;
    Ok(page_count_of(&document))
}

// ── shared plumbing ─────────────────────────────────────────────

/// pdfium's page indices are zero-based `i32`; the page spec is 1-based
/// `u16`, so every lookup converts here and nowhere else.
#[cfg(feature = "render")]
fn page_index(number: u16) -> PdfPageIndex {
    PdfPageIndex::from(number as i32 - 1)
}

#[cfg(feature = "render")]
fn page_count_of(document: &PdfDocument<'_>) -> u16 {
    document.pages().len().max(0) as u16
}

#[cfg(feature = "render")]
fn load<'a>(pdfium: &'a Pdfium, pdf: &Path) -> Result<PdfDocument<'a>, RenderError> {
    if !pdf.is_file() {
        return Err(RenderError::Missing(format!(
            "{}: no such file",
            pdf.display()
        )));
    }
    pdfium
        .load_pdf_from_file(pdf, None)
        .map_err(|error| RenderError::Data(format!("{}: {error}", pdf.display())))
}

/// The pages to work on: the caller's list (validated) or every page.
#[cfg(feature = "render")]
fn select_pages(
    document: &PdfDocument<'_>,
    pages: Option<&[u16]>,
) -> Result<Vec<u16>, RenderError> {
    let page_count = page_count_of(&document);
    match pages {
        Some(pages) if !pages.is_empty() => {
            for &page in pages {
                if page < 1 || page > page_count {
                    return Err(RenderError::Data(out_of_range(page as u32, page_count)));
                }
            }
            Ok(pages.to_vec())
        }
        _ => all_pages(page_count).map_err(RenderError::Data),
    }
}

#[cfg(feature = "render")]
fn check_quality(quality: u8, format: Format) -> Result<(), RenderError> {
    if format == Format::Jpeg && !(1..=100).contains(&quality) {
        return Err(RenderError::Data(format!(
            "--quality must be 1-100, got {quality}"
        )));
    }
    Ok(())
}

/// How a page becomes pixels: `--dpi`, or a fixed `--width`.
#[cfg(feature = "render")]
enum Scale {
    Dpi(u32),
    Width(u32),
}

/// `--dpi` and `--width` are mutually exclusive and exactly one ends up set.
///
/// All four failure texts live here so the CLI's exit 1 and the Python
/// `ValueError` say the same thing, and so a contradictory pair fails before
/// pdfium is loaded or a directory is created.
#[cfg(feature = "render")]
fn resolution(opts: &RenderOpts) -> Result<Scale, RenderError> {
    match (opts.dpi, opts.width) {
        (Some(_), Some(_)) => Err(RenderError::Data(
            "--dpi and --width are mutually exclusive".to_string(),
        )),
        (Some(0), None) => Err(RenderError::Data("--dpi must be at least 1".to_string())),
        (Some(dpi), None) => Ok(Scale::Dpi(dpi)),
        (None, Some(0)) => Err(RenderError::Data("--width must be at least 1".to_string())),
        (None, Some(width)) => Ok(Scale::Width(width)),
        (None, None) => Err(RenderError::Data(
            "one of --dpi or --width is required".to_string(),
        )),
    }
}

/// Pixel size of a page: points → pixels at `dpi`, or `width` with the height
/// keeping the aspect ratio.
#[cfg(feature = "render")]
fn page_pixels(page: &PdfPage<'_>, opts: &RenderOpts) -> Result<(u32, u32), RenderError> {
    let width_pt = page.width().value;
    let height_pt = page.height().value;
    match resolution(opts)? {
        Scale::Dpi(dpi) => {
            let scale = dpi as f32 / 72.0;
            Ok((round_px(width_pt * scale), round_px(height_pt * scale)))
        }
        Scale::Width(width) => Ok((
            width,
            round_px(width as f32 * height_pt / width_pt.max(f32::EPSILON)),
        )),
    }
}

#[cfg(feature = "render")]
fn round_px(value: f32) -> u32 {
    (value.round().max(1.0)) as u32
}

/// A rendered bitmap as an RGBA canvas, trimmed to `width * height * 4` (the
/// buffer may be stride-padded).
#[cfg(feature = "render")]
fn bitmap_to_canvas(
    bitmap: PdfBitmap<'_>,
    width: u32,
    height: u32,
    page: u16,
) -> Result<RgbaImage, RenderError> {
    let mut bytes = bitmap.as_rgba_bytes();
    let needed = (width as usize) * (height as usize) * 4;
    if bytes.len() < needed {
        return Err(RenderError::Pdfium(format!(
            "page {page}: pdfium returned {} bytes, expected {needed}",
            bytes.len()
        )));
    }
    bytes.truncate(needed);
    RgbaImage::from_raw(width, height, bytes).ok_or_else(|| {
        RenderError::Pdfium(format!(
            "page {page}: pdfium returned a bitmap of the wrong size"
        ))
    })
}

/// Render one page as a transparent tile of the given pixel width: blank page
/// areas keep alpha 0, so the sheet's background shows through.
#[cfg(feature = "render")]
fn render_tile(page: &PdfPage<'_>, width: u32) -> Result<RgbaImage, RenderError> {
    let width_pt = page.width().value.max(f32::EPSILON);
    let height = round_px(width as f32 * page.height().value / width_pt);
    let config = PdfRenderConfig::new()
        .set_target_size(width as i32, height as i32)
        .set_clear_color(PdfColor::new(0, 0, 0, 0));
    let bitmap = page
        .render_with_config(&config)
        .map_err(|error| RenderError::Pdfium(format!("page could not be rendered: {error}")))?;
    bitmap_to_canvas(bitmap, width, height, 0)
}

#[cfg(feature = "render")]
fn create_dir(dir: &Path) -> Result<(), RenderError> {
    std::fs::create_dir_all(dir)
        .map_err(|error| RenderError::Io(format!("{}: {error}", dir.display())))
}

#[cfg(feature = "render")]
fn write(path: &Path, bytes: &[u8]) -> Result<(), RenderError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            create_dir(parent)?;
        }
    }
    std::fs::write(path, bytes)
        .map_err(|error| RenderError::Io(format!("{}: {error}", path.display())))
}

#[cfg(feature = "render")]
fn background_pixel(background: Background) -> Rgba<u8> {
    match background {
        Background::White => Rgba([255, 255, 255, 255]),
        Background::Transparent => Rgba([0, 0, 0, 0]),
        Background::Rgb([r, g, b]) => Rgba([r, g, b, 255]),
    }
}

#[cfg(feature = "render")]
fn encode(canvas: &RgbaImage, format: Format, quality: u8) -> Result<Vec<u8>, RenderError> {
    let mut bytes = Vec::new();
    let (width, height) = (canvas.width(), canvas.height());
    let failed = |error: image::ImageError| RenderError::Io(format!("encoding failed: {error}"));

    match format {
        Format::Png => image::codecs::png::PngEncoder::new(&mut bytes)
            .write_image(canvas.as_raw(), width, height, ExtendedColorType::Rgba8)
            .map_err(failed)?,
        Format::Webp => image::codecs::webp::WebPEncoder::new_lossless(&mut bytes)
            .write_image(canvas.as_raw(), width, height, ExtendedColorType::Rgba8)
            .map_err(failed)?,
        Format::Jpeg => {
            // JPEG has no alpha channel; the sheet background is always opaque
            // by the time we get here (transparent + jpg is rejected).
            let rgb = image::DynamicImage::ImageRgba8(canvas.clone()).into_rgb8();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, quality)
                .write_image(rgb.as_raw(), width, height, ExtendedColorType::Rgb8)
                .map_err(failed)?;
        }
        Format::Pdf => {
            return Err(RenderError::Data(
                "pdf sheets are built as PDF, not encoded".to_string(),
            ))
        }
    }
    Ok(bytes)
}

// ── raster overview ────────────────────────────────────────────

#[cfg(feature = "render")]
fn overview_raster(
    pdf: &Path,
    document: &PdfDocument<'_>,
    sheets: &[Vec<u16>],
    cols: u16,
    rows: u16,
    format: Format,
    opts: &OverviewOpts,
) -> Result<Vec<PathBuf>, RenderError> {
    // One cell size for every sheet: the largest page of the selection at
    // `tile_width`, so all sheets come out the same size.
    let cell_width = opts.tile_width;
    let mut cell_height = 0;
    for page_number in sheets.iter().flatten() {
        let page = document.pages().get(page_index(*page_number)).map_err(|error| {
            RenderError::Pdfium(format!("page {page_number} could not be opened: {error}"))
        })?;
        let width_pt = page.width().value.max(f32::EPSILON);
        let height = round_px(cell_width as f32 * page.height().value / width_pt);
        cell_height = cell_height.max(height);
    }

    let gap = opts.gap;
    let (cols, rows) = (u32::from(cols), u32::from(rows));
    let canvas_width = gap * (cols + 1) + cell_width * cols;
    let canvas_height = gap * (rows + 1) + cell_height * rows;

    let base = match &opts.out {
        Some(out) => out.clone(),
        None => default_overview_out(pdf, format),
    };
    let sheet_count = sheets.len() as u16;

    let mut written = Vec::with_capacity(sheets.len());
    for (index, sheet) in sheets.iter().enumerate() {
        let mut canvas = RgbaImage::from_pixel(
            canvas_width,
            canvas_height,
            background_pixel(opts.background),
        );

        for (cell, page_number) in sheet.iter().enumerate() {
            let page = document.pages().get(page_index(*page_number)).map_err(|error| {
                RenderError::Pdfium(format!("page {page_number} could not be opened: {error}"))
            })?;
            let tile = render_tile(&page, cell_width)?;

            let column = cell as u32 % cols;
            let row = cell as u32 / cols;
            // Centred in the cell: the tile is `cell_width` wide, the height
            // follows the page's aspect ratio.
            let x = gap + column * (cell_width + gap);
            let y = gap + row * (cell_height + gap) + (cell_height - tile.height()) / 2;
            image::imageops::overlay(&mut canvas, &tile, i64::from(x), i64::from(y));
        }

        let bytes = encode(&canvas, format, opts.quality)?;
        let path = if sheets.len() > 1 {
            numbered_file_name(&base, index as u16 + 1, sheet_count)
        } else {
            base.clone()
        };
        write(&path, &bytes)?;
        written.push(path);
    }
    Ok(written)
}

// ── vector N-up overview ───────────────────────────────────────

#[cfg(feature = "render")]
fn overview_pdf(
    pdf: &Path,
    document: &PdfDocument<'_>,
    sheets: &[Vec<u16>],
    cols: u16,
    rows: u16,
    opts: &OverviewOpts,
    extra_dirs: &[&Path],
) -> Result<Vec<PathBuf>, RenderError> {
    let pdfium = pdfium(opts.pdfium.as_deref(), extra_dirs)?;

    // Cell = the largest page of the selection, in points: the vector
    // equivalent of the raster cell, with no resolution of its own.
    let mut cell_width = 0f32;
    let mut cell_height = 0f32;
    for page_number in sheets.iter().flatten() {
        let page = document.pages().get(page_index(*page_number)).map_err(|error| {
            RenderError::Pdfium(format!("page {page_number} could not be opened: {error}"))
        })?;
        cell_width = cell_width.max(page.width().value);
        cell_height = cell_height.max(page.height().value);
    }

    let gap = opts.gap as f32;
    let (cols_f, rows_f) = (cols as f32, rows as f32);
    let sheet_width = gap * (cols_f + 1.0) + cell_width * cols_f;
    let sheet_height = gap * (rows_f + 1.0) + cell_height * rows_f;

    let mut destination = pdfium.create_new_pdf().map_err(|error| {
        RenderError::Pdfium(format!("a new PDF document could not be created: {error}"))
    })?;

    for sheet in sheets {
        let size = PdfPagePaperSize::new_custom(
            PdfPoints::new(sheet_width),
            PdfPoints::new(sheet_height),
        );
        let mut target = destination
            .pages_mut()
            .create_page_at_end(size)
            .map_err(|error| {
                RenderError::Pdfium(format!("an overview page could not be created: {error}"))
            })?;

        if let Background::Rgb([r, g, b]) = opts.background {
            let rect = PdfRect::new(
                PdfPoints::new(0.0),
                PdfPoints::new(0.0),
                PdfPoints::new(sheet_height),
                PdfPoints::new(sheet_width),
            );
            let background = PdfPagePathObject::new_rect(
                &destination,
                rect,
                None,
                None,
                Some(PdfColor::new(r, g, b, 255)),
            )
            .map_err(|error| {
                RenderError::Pdfium(format!("the sheet background could not be drawn: {error}"))
            })?;
            target
                .objects_mut()
                .insert_object_at_index(0, PdfPageObject::Path(background))
                .map_err(|error| {
                    RenderError::Pdfium(format!(
                        "the sheet background could not be placed: {error}"
                    ))
                })?;
        }

        for (cell, page_number) in sheet.iter().enumerate() {
            let mut source = document.pages().get(page_index(*page_number)).map_err(|error| {
                RenderError::Pdfium(format!("page {page_number} could not be opened: {error}"))
            })?;

            // The page arrives as a form XObject, so its text and vector
            // drawing stay vector — nothing is rasterised on the way in.
            // `objects_mut` is the accessor that keeps the document's own
            // lifetime; `objects()` re-borrows the page and the object would
            // not outlive it.
            let mut object = source
                .objects_mut()
                .copy_into_x_object_form_object(&mut destination)
                .map_err(|error| {
                    RenderError::Pdfium(format!(
                        "page {page_number} could not be placed in the overview: {error}"
                    ))
                })?;

            let (width_pt, height_pt) = (source.width().value, source.height().value);
            // Shrink to fit the cell, never enlarge: a page keeps its size.
            let scale = (cell_width / width_pt.max(f32::EPSILON))
                .min(cell_height / height_pt.max(f32::EPSILON))
                .min(1.0);
            let column = cell as f32 % cols_f;
            let row = cell as f32 / cols_f;
            let x = gap + column * (cell_width + gap) + (cell_width - width_pt * scale) / 2.0;
            let y = sheet_height
                - gap
                - row * (cell_height + gap)
                - cell_height
                + (cell_height - height_pt * scale) / 2.0;

            object
                .transform(scale, 0.0, 0.0, scale, x, y)
                .map_err(|error| {
                    RenderError::Pdfium(format!("page {page_number} could not be scaled: {error}"))
                })?;
            let index = target.objects().len();
            target
                .objects_mut()
                .insert_object_at_index(index, object)
                .map_err(|error| {
                    RenderError::Pdfium(format!("page {page_number} could not be placed: {error}"))
                })?;
        }
    }

    let out = match &opts.out {
        Some(out) => out.clone(),
        None => default_overview_out(pdf, Format::Pdf),
    };
    if let Some(parent) = out.parent() {
        if !parent.as_os_str().is_empty() {
            create_dir(parent)?;
        }
    }
    destination
        .save_to_file(&out)
        .map_err(|error| RenderError::Io(format!("{}: {error}", out.display())))?;
    Ok(vec![out])
}

// ────────────────────────────────────────────────────────────────
// tests
// ────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    // ── the page spec ──────────────────────────────────────────

    /// (spec, page_count, expectation) — every form and every error text.
    const SPECS: &[(&str, u16, Result<&[u16], &str>)] = &[
        // single pages, 1-based, in the order given
        ("1", 9, Ok(&[1])),
        ("9", 9, Ok(&[9])),
        ("01", 9, Ok(&[1])),
        // ranges
        ("1,3-5", 9, Ok(&[1, 3, 4, 5])),
        ("5-5", 9, Ok(&[5])),
        ("7-", 9, Ok(&[7, 8, 9])),
        ("-3", 9, Ok(&[1, 2, 3])),
        ("-1", 9, Ok(&[1])),
        ("2-", 3, Ok(&[2, 3])),
        // all
        ("all", 9, Ok(&[1, 2, 3, 4, 5, 6, 7, 8, 9])),
        ("all", 1, Ok(&[1])),
        (" ALL ", 2, Ok(&[1, 2])),
        // whitespace around items is ignored
        (" 1 , 3-5 ", 9, Ok(&[1, 3, 4, 5])),
        (" 3 - 5 ", 9, Ok(&[3, 4, 5])),
        ("1 , 2", 3, Ok(&[1, 2])),
        // duplicates are kept, in order
        ("1,1", 9, Ok(&[1, 1])),
        ("3,1,3", 9, Ok(&[3, 1, 3])),
        // empty items are skipped, an all-empty spec is an error
        ("1,,2", 9, Ok(&[1, 2])),
        ("", 9, Err(EMPTY_SELECTION)),
        ("   ", 9, Err(EMPTY_SELECTION)),
        (",", 9, Err(EMPTY_SELECTION)),
        ("1,", 9, Ok(&[1])),
        // out of range
        ("12", 9, Err("page 12 out of range: the PDF has 9 pages")),
        ("0", 9, Err("page 0 out of range: the PDF has 9 pages")),
        ("-0", 9, Err("bad page range '-0'")),
        ("0-", 9, Err("page 0 out of range: the PDF has 9 pages")),
        ("0-3", 9, Err("page 0 out of range: the PDF has 9 pages")),
        ("8-12", 9, Err("page 12 out of range: the PDF has 9 pages")),
        ("1", 0, Err("page 1 out of range: the PDF has 0 pages")),
        ("all", 0, Err(EMPTY_SELECTION)),
        ("70000", 9, Err("page 70000 out of range: the PDF has 9 pages")),
        // inverted and malformed ranges
        ("5-3", 9, Err("bad page range '5-3'")),
        ("3-1", 9, Err("bad page range '3-1'")),
        ("x", 9, Err("bad page spec 'x'")),
        ("1,x", 9, Err("bad page spec 'x'")),
        ("x-y", 9, Err("bad page spec 'x-y'")),
        ("1-2-3", 9, Err("bad page spec '1-2-3'")),
        ("--5", 9, Err("bad page spec '--5'")),
        ("+1", 9, Err("bad page spec '+1'")),
        ("-1.5", 9, Err("bad page spec '-1.5'")),
        ("1.5", 9, Err("bad page spec '1.5'")),
        ("e", 9, Err("bad page spec 'e'")),
        ("al", 9, Err("bad page spec 'al'")),
    ];

    #[test]
    fn spec_table() {
        for (spec, page_count, expected) in SPECS {
            let got = parse_page_spec(spec, *page_count);
            let got = got.as_deref().map_err(String::as_str);
            assert_eq!(got, *expected, "spec {spec:?} over {page_count} pages");
        }
    }

    #[test]
    fn spec_keeps_the_given_order() {
        assert_eq!(parse_page_spec("5,1,3-4", 9).unwrap(), vec![5, 1, 3, 4]);
        assert_eq!(parse_page_spec("2,2,2", 2).unwrap(), vec![2, 2, 2]);
    }

    // ── formats, backgrounds, defaults ─────────────────────────

    #[test]
    fn format_parses_and_names_its_extension() {
        assert_eq!(Format::parse("png").unwrap().extension(), "png");
        assert_eq!(Format::parse(" WEBP ").unwrap().extension(), "webp");
        assert_eq!(Format::parse("jpg").unwrap().extension(), "jpg");
        assert_eq!(Format::parse("jpeg").unwrap().extension(), "jpg");
        assert_eq!(Format::parse("pdf").unwrap().extension(), "pdf");
        assert_eq!(
            Format::parse("gif").unwrap_err(),
            "bad format 'gif': use png, webp, jpg or pdf"
        );
        assert_eq!(
            Format::parse("").unwrap_err(),
            "bad format '': use png, webp, jpg or pdf"
        );
    }

    #[test]
    fn background_parses_white_transparent_and_hex() {
        assert_eq!(Background::parse("white").unwrap(), Background::White);
        assert_eq!(Background::parse(" White ").unwrap(), Background::White);
        assert_eq!(
            Background::parse("transparent").unwrap(),
            Background::Transparent
        );
        assert_eq!(
            Background::parse("#1a2b3c").unwrap(),
            Background::Rgb([0x1a, 0x2b, 0x3c])
        );
        assert_eq!(
            Background::parse("1a2b3c").unwrap(),
            Background::Rgb([0x1a, 0x2b, 0x3c])
        );
        assert_eq!(
            Background::parse("nope").unwrap_err(),
            "bad background 'nope': use white, transparent or #rrggbb"
        );
        assert_eq!(
            Background::parse("#12345").unwrap_err(),
            "bad background '#12345': use white, transparent or #rrggbb"
        );
        assert_eq!(
            Background::parse("#12345z").unwrap_err(),
            "bad background '#12345z': use white, transparent or #rrggbb"
        );
    }

    #[test]
    fn option_defaults_are_the_documented_ones() {
        let render = RenderOpts::default();
        assert_eq!(render.format, Format::Png);
        assert_eq!(render.dpi, Some(150));
        assert_eq!(render.width, None);
        assert_eq!(render.quality, 90);
        assert_eq!(render.pages, None);
        assert_eq!(render.out_dir, None);

        let overview = OverviewOpts::default();
        assert_eq!(overview.format, Format::Png);
        assert_eq!(overview.tile_width, 400);
        assert_eq!(overview.gap, 16);
        assert_eq!(overview.background, Background::White);
        assert_eq!(overview.quality, 90);
        assert_eq!(overview.per_sheet, None);
        assert_eq!(overview.cols, None);
        assert_eq!(overview.out, None);
    }

    #[test]
    fn default_columns_are_the_ceil_of_the_square_root() {
        assert_eq!(default_cols(1), 1);
        assert_eq!(default_cols(2), 2);
        assert_eq!(default_cols(3), 2);
        assert_eq!(default_cols(4), 2);
        assert_eq!(default_cols(5), 3);
        assert_eq!(default_cols(9), 3);
        assert_eq!(default_cols(10), 4);
    }

    // ── file names ─────────────────────────────────────────────

    #[test]
    fn page_names_pad_to_the_page_count_digits() {
        assert_eq!(page_file_name("paper", 1, 3, Format::Png), "paper-p1.png");
        assert_eq!(page_file_name("paper", 3, 9, Format::Png), "paper-p3.png");
        assert_eq!(page_file_name("paper", 1, 12, Format::Png), "paper-p01.png");
        assert_eq!(page_file_name("paper", 12, 12, Format::Png), "paper-p12.png");
        assert_eq!(
            page_file_name("paper", 2, 100, Format::Webp),
            "paper-p002.webp"
        );
        assert_eq!(page_file_name("paper", 7, 9, Format::Jpeg), "paper-p7.jpg");
    }

    #[test]
    fn sheet_names_take_the_out_stem_and_at_least_two_digits() {
        // The default `-o` name, numbered per sheet.
        let base = Path::new("/out/paper-overview.webp");
        assert_eq!(
            numbered_file_name(base, 1, 2),
            PathBuf::from("/out/paper-overview-01.webp")
        );
        assert_eq!(
            numbered_file_name(base, 2, 2),
            PathBuf::from("/out/paper-overview-02.webp")
        );
        // An explicit `-o` keeps its own stem.
        assert_eq!(
            numbered_file_name(Path::new("out/sheets.png"), 1, 2),
            PathBuf::from("out/sheets-01.png")
        );
        // Twelve sheets pad to two digits, a bare name has no directory.
        assert_eq!(
            numbered_file_name(Path::new("sheets.png"), 10, 12),
            PathBuf::from("sheets-10.png")
        );
    }

    #[test]
    fn default_outputs_sit_next_to_the_pdf() {
        let pdf = Path::new("/tmp/out/paper.pdf");
        assert_eq!(default_out_dir(pdf), PathBuf::from("/tmp/out/paper-pages"));
        assert_eq!(
            default_overview_out(pdf, Format::Webp),
            PathBuf::from("/tmp/out/paper-overview.webp")
        );
        // A bare file name has no directory to sit in.
        let bare = Path::new("paper.pdf");
        assert_eq!(default_out_dir(bare), PathBuf::from("paper-pages"));
        assert_eq!(
            default_overview_out(bare, Format::Pdf),
            PathBuf::from("paper-overview.pdf")
        );
    }

    // ── errors ─────────────────────────────────────────────────

    #[test]
    fn every_render_error_names_its_kind() {
        assert_eq!(RenderError::Data("x".into()).kind(), ErrorKind::Data);
        assert_eq!(RenderError::Missing("x".into()).kind(), ErrorKind::NotFound);
        assert_eq!(RenderError::Io("x".into()).kind(), ErrorKind::Io);
        assert_eq!(
            RenderError::PdfiumNotFound("x".into()).kind(),
            ErrorKind::Pdfium
        );
        assert_eq!(RenderError::Pdfium("x".into()).kind(), ErrorKind::Pdfium);
        assert_eq!(ErrorKind::Pdfium.name(), "PdfiumNotFound");
        assert_eq!(RenderError::Data("m".into()).to_string(), "m");
    }

    #[test]
    fn not_found_text_lists_the_places_searched_and_the_fix() {
        let searched = vec![
            PathBuf::from("/a/pdfium.dll"),
            PathBuf::from("/b/vendor/pdfium/win-x64"),
        ];
        let message = not_found_message(&searched);
        assert!(
            message.starts_with(
                "pdfium library not found (looked in: /a/pdfium.dll, /b/vendor/pdfium/win-x64"
            ),
            "{message}"
        );
        // pdfium's own system search is a Linux-only step, so only a Linux
        // build may claim to have looked there.
        assert_eq!(
            message.contains("the system library path"),
            cfg!(target_os = "linux"),
            "{message}"
        );
        assert!(
            message.contains(
                "in a source checkout run `python scripts/fetch_pdfium.py` and set \
                 IKAT_PDFIUM to vendor/pdfium"
            ),
            "{message}"
        );
        assert!(message.contains(platform_dir()), "{message}");
        assert!(message.contains("`python scripts/fetch_pdfium.py --dest python/ikat` for an editable install"), "{message}");
    }

    // ── the lookup order (fake directories) ────────────────────

    struct FakeDirs {
        root: PathBuf,
    }

    impl FakeDirs {
        fn new(name: &str) -> Self {
            let root =
                std::env::temp_dir().join(format!("ikat-render-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).expect("fake root");
            Self { root }
        }

        /// A directory holding a (fake) library file for this platform.
        fn with_library(&self, name: &str) -> PathBuf {
            let dir = self.root.join(name);
            std::fs::create_dir_all(&dir).expect("fake library dir");
            std::fs::write(dir.join(library_file_name()), b"not really pdfium")
                .expect("fake library");
            dir
        }

        fn empty(&self, name: &str) -> PathBuf {
            let dir = self.root.join(name);
            std::fs::create_dir_all(&dir).expect("fake empty dir");
            dir
        }
    }

    impl Drop for FakeDirs {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn search_order_is_explicit_env_exe_extra_then_the_dev_vendor() {
        let fake = FakeDirs::new("order");
        let (explicit, env, exe, extra) = (
            fake.with_library("explicit"),
            fake.with_library("env"),
            fake.with_library("exe"),
            fake.with_library("extra"),
        );
        // Step 5 is one directory, handed in whole by the debug build.
        let dev_vendor = fake.with_library("checkout/vendor/pdfium");

        let inputs = LookupInputs {
            explicit: Some(explicit.join(library_file_name())),
            env: Some(env.clone()),
            exe_dir: Some(exe.clone()),
            extra_dirs: vec![extra.clone()],
            dev_vendor: Some(dev_vendor.clone()),
        };

        assert_eq!(
            search_paths(&inputs),
            vec![
                explicit.join(library_file_name()),
                env,
                exe,
                extra,
                dev_vendor,
            ]
        );
    }

    /// The hole this rule closes: a `pdfium.dll` planted in the directory ikat
    /// is run from (a downloaded repo or archive) must never be loaded.
    #[test]
    fn the_current_directory_is_never_part_of_the_lookup() {
        let fake = FakeDirs::new("cwd");
        let planted = fake.root.join("vendor").join("pdfium").join(platform_dir());
        std::fs::create_dir_all(&planted).expect("planted dir");
        std::fs::write(planted.join(library_file_name()), b"planted").expect("planted library");

        // Empty inputs search nothing at all: there is no cwd field and no
        // ancestor walk to reach `fake.root`.
        let empty = LookupInputs::default();
        assert!(search_paths(&empty).is_empty(), "{:?}", search_paths(&empty));
        assert_eq!(find_library(&empty).0, None);

        // Nor does the environment-derived set name the planted tree (the
        // debug build's step 5 is the checkout, not wherever we happen to be).
        let searched = search_paths(&LookupInputs::from_environment(None, &[]));
        assert!(
            !searched.iter().any(|path| path.starts_with(&fake.root)),
            "the lookup reached a planted tree: {searched:?}"
        );
    }

    #[test]
    fn the_dev_vendor_step_is_a_debug_build_convenience_only() {
        #[cfg(debug_assertions)]
        {
            let dir = dev_vendor_dir().expect("a debug build knows its manifest directory");
            assert!(
                dir.ends_with(Path::new("vendor").join("pdfium").join(platform_dir())),
                "{}",
                dir.display()
            );
            let inputs = LookupInputs {
                dev_vendor: Some(dir.clone()),
                ..LookupInputs::default()
            };
            assert_eq!(search_paths(&inputs).last(), Some(&dir), "step 5 is last");
        }
        #[cfg(not(debug_assertions))]
        {
            assert_eq!(
                dev_vendor_dir(),
                None,
                "release builds have no dev-vendor step"
            );
        }
    }

    #[test]
    fn a_miss_is_pdfium_not_found_except_where_the_system_search_is_allowed() {
        let fake = FakeDirs::new("sysfallback");
        let inputs = LookupInputs {
            explicit: Some(fake.empty("nothing-here")),
            ..LookupInputs::default()
        };
        assert_eq!(SYSTEM_FALLBACK, cfg!(target_os = "linux"));
        let outcome = locate_pdfium_with(&inputs, SYSTEM_FALLBACK);
        if cfg!(target_os = "linux") {
            assert_eq!(outcome.unwrap(), PdfiumSource::System);
        } else {
            let error = outcome.unwrap_err();
            assert_eq!(error.kind(), ErrorKind::Pdfium);
            assert!(
                !error.to_string().contains("the system library path"),
                "{error}"
            );
        }
    }

    #[test]
    fn first_candidate_with_a_library_wins() {
        let fake = FakeDirs::new("first");
        let empty = fake.empty("first");
        let second = fake.with_library("second");
        let third = fake.with_library("third");

        let inputs = LookupInputs {
            explicit: Some(empty),
            env: Some(second.clone()),
            exe_dir: Some(third),
            ..LookupInputs::default()
        };

        let (found, searched) = find_library(&inputs);
        assert_eq!(found, Some(second.join(library_file_name())));
        assert_eq!(searched.len(), 3);
    }

    #[test]
    fn an_explicit_library_file_is_used_as_it_is() {
        let fake = FakeDirs::new("file");
        let dir = fake.with_library("dir");
        let file = dir.join(library_file_name());
        assert_eq!(library_at(&file), Some(file.clone()));
        assert_eq!(library_at(&dir), Some(file));
        assert_eq!(library_at(&fake.empty("nothing")), None);
    }

    #[test]
    fn a_missing_library_reports_every_candidate() {
        let fake = FakeDirs::new("missing");
        let inputs = LookupInputs {
            explicit: Some(fake.empty("one")),
            env: Some(fake.empty("two")),
            ..LookupInputs::default()
        };

        let error = locate_pdfium_with(&inputs, false).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Pdfium);
        let message = error.to_string();
        assert!(
            message.starts_with("pdfium library not found (looked in: "),
            "{message}"
        );
        assert!(message.contains("one"), "{message}");
        assert!(message.contains("two"), "{message}");
        assert!(message.contains("set IKAT_PDFIUM or pass --pdfium"), "{message}");
    }

    #[test]
    fn a_found_library_is_returned_with_its_path() {
        let fake = FakeDirs::new("found");
        let dir = fake.with_library("lib");
        let inputs = LookupInputs {
            explicit: Some(dir.clone()),
            ..LookupInputs::default()
        };
        assert_eq!(
            locate_pdfium_with(&inputs, false).unwrap(),
            PdfiumSource::Library(dir.join(library_file_name()))
        );
    }

    // ── end to end, with the real pdfium ───────────────────────

    #[cfg(feature = "render")]
    mod rendering {
        use super::*;

        fn fixture() -> PathBuf {
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/render/three-pages.pdf")
        }

        /// The fixture's page size in points: letter, the default template's
        /// paper.
        const PAGE_WIDTH_PT: f32 = 612.0;
        const PAGE_HEIGHT_PT: f32 = 792.0;

        /// A fresh output directory per test, removed again when the guard
        /// drops: a run must not leave `%TEMP%/ikat-render-test-*` behind
        /// (stage P2 fixed that for the P1 tests).
        struct TestDir(PathBuf);

        impl TestDir {
            fn new(name: &str) -> Self {
                let dir = std::env::temp_dir()
                    .join(format!("ikat-render-test-{name}-{}", std::process::id()));
                let _ = std::fs::remove_dir_all(&dir);
                std::fs::create_dir_all(&dir).expect("output dir");
                Self(dir)
            }
        }

        impl std::ops::Deref for TestDir {
            type Target = Path;

            fn deref(&self) -> &Path {
                &self.0
            }
        }

        impl Drop for TestDir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        /// Where this test writes, fresh on every run.
        fn out_dir(name: &str) -> TestDir {
            TestDir::new(name)
        }

        /// The library the lookup finds, or `None` with the reason printed:
        /// these tests only run where `scripts/fetch_pdfium.py` has been run.
        fn pdfium_library() -> Option<PathBuf> {
            let inputs = LookupInputs::from_environment(None, &[]);
            let (found, searched) = find_library(&inputs);
            if found.is_none() {
                println!(
                    "skipping: pdfium not found (run `python scripts/fetch_pdfium.py`); {}",
                    not_found_message(&searched)
                );
            }
            found
        }

        #[test]
        fn renders_every_page_at_the_dpi_and_width_sizes() {
            let Some(library) = pdfium_library() else {
                return;
            };
            let dir = out_dir("pages");

            // --dpi 150 on letter paper: points * 150/72, rounded. The two
            // resolution cases write to their own directories, so a run leaves
            // both sets of files to look at.
            let opts = RenderOpts {
                pdfium: Some(library.clone()),
                out_dir: Some(dir.join("dpi")),
                ..RenderOpts::default()
            };
            let written = render_pages(&fixture(), &opts).expect("render at 150 dpi");
            let names: Vec<String> = written
                .iter()
                .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
                .collect();
            assert_eq!(
                names,
                vec![
                    "three-pages-p1.png",
                    "three-pages-p2.png",
                    "three-pages-p3.png"
                ]
            );

            assert_eq!(
                (
                    round_px(PAGE_WIDTH_PT * 150.0 / 72.0),
                    round_px(PAGE_HEIGHT_PT * 150.0 / 72.0)
                ),
                (1275, 1650),
                "letter at 150 dpi"
            );
            for path in &written {
                assert_eq!(png_size(path), (1275, 1650), "{}", path.display());
            }

            // --width 600: the height keeps the page's aspect ratio.
            let opts = RenderOpts {
                dpi: None,
                width: Some(600),
                pdfium: Some(library),
                out_dir: Some(dir.join("width")),
                ..RenderOpts::default()
            };
            let written = render_pages(&fixture(), &opts).expect("render at 600 px");
            for path in &written {
                let (width, height) = png_size(path);
                assert_eq!(width, 600, "{}", path.display());
                assert_eq!(
                    height,
                    round_px(600.0 * PAGE_HEIGHT_PT / PAGE_WIDTH_PT),
                    "{}",
                    path.display()
                );
            }
        }

        #[test]
        fn each_format_writes_its_magic_bytes() {
            let Some(library) = pdfium_library() else {
                return;
            };
            let dir = out_dir("formats");

            for (format, magic) in [
                (Format::Png, b"\x89PNG\r\n\x1a\n".as_slice()),
                (Format::Webp, b"RIFF".as_slice()),
                (Format::Jpeg, b"\xff\xd8\xff".as_slice()),
            ] {
                let opts = RenderOpts {
                    pages: Some(vec![2]),
                    format,
                    dpi: None,
                    width: Some(200),
                    pdfium: Some(library.clone()),
                    out_dir: Some(dir.join(format.extension())),
                    ..RenderOpts::default()
                };
                let written = render_pages(&fixture(), &opts).expect("render one page");
                assert_eq!(written.len(), 1);
                let bytes = std::fs::read(&written[0]).expect("written file");
                assert!(
                    bytes.starts_with(magic),
                    "{}: {:?}",
                    format.extension(),
                    &bytes[..8]
                );
                // The page number, not the selection index: page 2.
                assert_eq!(
                    written[0].file_name().unwrap().to_string_lossy(),
                    "three-pages-p2.".to_string() + format.extension()
                );
            }
        }

        #[test]
        fn a_partly_selected_run_still_pads_to_the_page_count() {
            let Some(library) = pdfium_library() else {
                return;
            };
            let dir = out_dir("selection");
            let opts = RenderOpts {
                pages: Some(vec![3, 1]),
                dpi: None,
                width: Some(120),
                pdfium: Some(library),
                out_dir: Some(dir.to_path_buf()),
                ..RenderOpts::default()
            };
            let written = render_pages(&fixture(), &opts).expect("render two pages");
            let names: Vec<String> = written
                .iter()
                .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
                .collect();
            // Order kept: page 3 then page 1.
            assert_eq!(names, vec!["three-pages-p3.png", "three-pages-p1.png"]);
        }

        #[test]
        fn overview_grid_is_gap_plus_columns_and_rows_of_cells() {
            let Some(library) = pdfium_library() else {
                return;
            };
            let dir = out_dir("grid");

            // 3 pages, no --per-sheet: one sheet, cols = ceil(sqrt(3)) = 2,
            // rows = 2, cells sized to the largest page at tile width 200.
            let opts = OverviewOpts {
                tile_width: 200,
                gap: 10,
                pdfium: Some(library.clone()),
                out: Some(dir.join("grid.png")),
                ..OverviewOpts::default()
            };
            let written = render_overview(&fixture(), &opts).expect("overview");
            assert_eq!(written, vec![dir.join("grid.png")]);

            assert_eq!(
                round_px(200.0 * PAGE_HEIGHT_PT / PAGE_WIDTH_PT),
                259,
                "a 200 px wide letter tile is 259 px tall"
            );
            let cell_height = 259;
            let width = 10 * (2 + 1) + 200 * 2;
            let height = 10 * (2 + 1) + cell_height * 2;
            assert_eq!(png_size(&written[0]), (width, height));

            // --cols 3 over 3 pages: one row, three cells, still one sheet.
            let opts = OverviewOpts {
                cols: Some(3),
                tile_width: 100,
                gap: 0,
                pdfium: Some(library),
                out: Some(dir.join("row.png")),
                ..OverviewOpts::default()
            };
            let written = render_overview(&fixture(), &opts).expect("overview row");
            let cell_height = round_px(100.0 * PAGE_HEIGHT_PT / PAGE_WIDTH_PT);
            assert_eq!(png_size(&written[0]), (100 * 3, cell_height));
        }

        #[test]
        fn per_sheet_splits_into_equal_sheets_with_numbered_names() {
            let Some(library) = pdfium_library() else {
                return;
            };
            let dir = out_dir("sheets");

            // 3 pages, --per-sheet 2 -> 2 sheets of 2 cells; the second is
            // half empty but keeps the sheet size.
            let opts = OverviewOpts {
                per_sheet: Some(2),
                tile_width: 150,
                gap: 8,
                pdfium: Some(library.clone()),
                out: Some(dir.join("split.png")),
                ..OverviewOpts::default()
            };
            let written = render_overview(&fixture(), &opts).expect("split overview");
            let names: Vec<String> = written
                .iter()
                .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
                .collect();
            assert_eq!(
                names,
                vec!["split-01.png", "split-02.png"],
                "several sheets get -01/-02 on the stem"
            );

            let cell_height = round_px(150.0 * PAGE_HEIGHT_PT / PAGE_WIDTH_PT);
            // cols = ceil(sqrt(2)) = 2, rows = ceil(2/2) = 1: both sheets are
            // two cells wide and one cell tall, even the sheet with one page.
            let expected = (8 * 3 + 150 * 2, 8 * 2 + cell_height);
            for path in &written {
                assert_eq!(png_size(path), expected, "{}", path.display());
            }

            // --per-sheet larger than the selection: one sheet, no suffix.
            let opts = OverviewOpts {
                per_sheet: Some(9),
                tile_width: 100,
                pdfium: Some(library),
                out: Some(dir.join("one.png")),
                ..OverviewOpts::default()
            };
            let written = render_overview(&fixture(), &opts).expect("one sheet");
            assert_eq!(written, vec![dir.join("one.png")]);
        }

        #[test]
        fn a_transparent_background_leaves_the_gaps_transparent() {
            let Some(library) = pdfium_library() else {
                return;
            };
            let dir = out_dir("transparent");

            let opts = OverviewOpts {
                tile_width: 200,
                gap: 12,
                background: Background::Transparent,
                pdfium: Some(library.clone()),
                out: Some(dir.join("clear.png")),
                ..OverviewOpts::default()
            };
            let written = render_overview(&fixture(), &opts).expect("transparent overview");
            let canvas = decode_png(&written[0]);

            // The border gap is the background: alpha 0 there, and the page's
            // ink paints alpha above zero somewhere inside the first tile.
            for (x, y) in [
                (0, 0),
                (canvas.width() - 1, 0),
                (0, canvas.height() - 1),
            ] {
                assert_eq!(decoded_alpha(&canvas, x, y), 0, "gap pixel {x},{y}");
            }
            let inked = (0..canvas.height())
                .flat_map(|y| (0..canvas.width()).map(move |x| (x, y)))
                .any(|(x, y)| {
                    (12..212).contains(&x)
                        && (12..271).contains(&y)
                        && decoded_alpha(&canvas, x, y) > 0
                });
            assert!(inked, "the first tile's ink is not transparent");

            // White, by contrast, is opaque everywhere.
            let opts = OverviewOpts {
                background: Background::White,
                out: Some(dir.join("white.png")),
                ..opts
            };
            let written = render_overview(&fixture(), &opts).expect("white overview");
            let canvas = decode_png(&written[0]);
            assert_eq!(decoded_alpha(&canvas, 0, 0), 255);
        }

        #[test]
        fn the_pdf_overview_is_vector_and_one_page_per_sheet() {
            let Some(library) = pdfium_library() else {
                return;
            };
            let dir = out_dir("pdf");

            // 3 pages, --per-sheet 2 -> cols 2, rows 1; cells = the page size
            // in points, gap 16 pt.
            let opts = OverviewOpts {
                format: Format::Pdf,
                gap: 16,
                per_sheet: Some(2),
                pdfium: Some(library),
                out: Some(dir.join("nup.pdf")),
                ..OverviewOpts::default()
            };
            let written = render_overview(&fixture(), &opts).expect("pdf overview");
            assert_eq!(written, vec![dir.join("nup.pdf")]);

            let inputs = LookupInputs::from_environment(None, &[]);
            let (found, _) = find_library(&inputs);
            let pdfium = pdfium(found.as_deref(), &[]).expect("pdfium");
            let document = pdfium
                .load_pdf_from_file(&written[0], None)
                .expect("the overview loads");

            assert_eq!(document.pages().len(), 2, "one PDF page per sheet");
            // cols = ceil(sqrt(2)) = 2, rows = 1; cells are the page size.
            let sheet_width = 16.0 * 3.0 + PAGE_WIDTH_PT * 2.0;
            let sheet_height = 16.0 * 2.0 + PAGE_HEIGHT_PT;
            for index in 0..document.pages().len() {
                let page = document.pages().get(index).expect("sheet page");
                assert!(
                    (page.width().value - sheet_width).abs() < 0.5,
                    "{}",
                    page.width().value
                );
                assert!(
                    (page.height().value - sheet_height).abs() < 0.5,
                    "{}",
                    page.height().value
                );

                // Text and paths arrive as form XObjects, not as rasters.
                let objects = page.objects();
                let forms = objects
                    .iter()
                    .filter(|object| object.object_type() == PdfPageObjectType::XObjectForm)
                    .count();
                let images = objects
                    .iter()
                    .filter(|object| object.object_type() == PdfPageObjectType::Image)
                    .count();
                assert!(forms >= 1, "sheet {index} carries the page as a form XObject");
                assert_eq!(images, 0, "sheet {index} has no raster image");
            }

            // And the file itself has no /Image object: the source pages are
            // text and rules only, so nothing was rasterised on the way in.
            let bytes = std::fs::read(&written[0]).expect("overview bytes");
            assert!(
                !bytes.windows(6).any(|window| window == b"/Image"),
                "the vector overview holds no image object"
            );
        }

        #[test]
        fn a_pdf_overview_of_every_page_is_a_single_file() {
            let Some(library) = pdfium_library() else {
                return;
            };
            let dir = out_dir("pdf-all");
            let opts = OverviewOpts {
                format: Format::Pdf,
                pdfium: Some(library),
                out: Some(dir.join("all.pdf")),
                ..OverviewOpts::default()
            };
            let written = render_overview(&fixture(), &opts).expect("pdf overview");
            // No --per-sheet: every selected page on one sheet, one file.
            assert_eq!(written, vec![dir.join("all.pdf")]);
        }

        #[test]
        fn bad_options_are_data_errors_before_any_work() {
            let dir = out_dir("errors");
            let pdfium = Some(PathBuf::from("does-not-matter"));

            let both = RenderOpts {
                dpi: Some(150),
                width: Some(400),
                pages: Some(vec![1]),
                out_dir: Some(dir.to_path_buf()),
                pdfium: pdfium.clone(),
                ..RenderOpts::default()
            };
            let error = render_pages(&fixture(), &both).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::Data);
            assert_eq!(error.to_string(), "--dpi and --width are mutually exclusive");

            let transparent_pdf = OverviewOpts {
                format: Format::Pdf,
                background: Background::Transparent,
                out: Some(dir.join("t.pdf")),
                pdfium: pdfium.clone(),
                ..OverviewOpts::default()
            };
            assert_eq!(
                render_overview(&fixture(), &transparent_pdf)
                    .unwrap_err()
                    .to_string(),
                "transparent background needs --format png or webp"
            );

            let missing = RenderOpts {
                out_dir: Some(dir.to_path_buf()),
                pdfium,
                ..RenderOpts::default()
            };
            let error = render_pages(Path::new("no-such-file.pdf"), &missing).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::NotFound);
        }

        // ── reading the output back ────────────────────────────

        fn png_size(path: &Path) -> (u32, u32) {
            let canvas = decode_png(path);
            (canvas.width(), canvas.height())
        }

        /// Decode a written png with the `png` feature's reader, so the pixels
        /// the tests inspect are the pixels the encoder produced.
        fn decode_png(path: &Path) -> RgbaImage {
            let bytes = std::fs::read(path).expect("png bytes");
            assert!(
                bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
                "not a png: {}",
                path.display()
            );
            image::ImageReader::new(std::io::Cursor::new(bytes))
                .with_guessed_format()
                .expect("png format")
                .decode()
                .expect("png decodes")
                .into_rgba8()
        }

        fn decoded_alpha(canvas: &RgbaImage, x: u32, y: u32) -> u8 {
            canvas.get_pixel(x, y).0[3]
        }
    }
}
