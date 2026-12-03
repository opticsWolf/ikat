//! Run the optional Rust MCP server over stdio (stage R5 follow-up).
//!
//! ```console
//! cargo run --features mcp --example mcp_stdio
//! ```
//!
//! This is a development entry point, not the `ikat` CLI: stage R4 owns
//! the command tree. It exists so the same registry can be driven by any
//! MCP client without Python.

#[cfg(feature = "mcp")]
fn main() -> Result<(), _core::mcp::ServeError> {
    _core::mcp::serve_stdio()
}

#[cfg(not(feature = "mcp"))]
fn main() {
    eprintln!("build with --features mcp to serve the registry over stdio");
}
