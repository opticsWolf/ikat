//! The native `ikat` binary (stage R4): one line into [`cli::run`].
//!
//! Everything else — the argument tree, the subcommands, the output —
//! is the library's, so the binary and `_core.cli_main` cannot drift;
//! `cli::run` is also what installs the Windows console writers
//! (`src/console.rs`). Built with `--features cli`
//! (`[[bin]] required-features`), i.e. no Python in the dependency
//! graph at all.

fn main() {
    std::process::exit(_core::cli::run(std::env::args().skip(1)));
}
