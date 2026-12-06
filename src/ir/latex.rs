//! The LaTeX backend for `ir::inline` spans.
//!
//! One function, one contract: `spans_to_latex(&parse(t)?)` is byte for
//! byte what `esc::inline(t)` produced, so the golden documents do not
//! move when the inline stage became data. `esc.rs` keeps the string
//! implementation as the oracle that pins it (`ir::parity`).
//!
//! The escaping mode travels with the enclosing span, because the
//! reference pipeline escaped at two different moments and in two
//! different vocabularies: prose goes through `esc_text` (subscripts,
//! superscripts, combining folds), code through `esc_code` (the same
//! character table, no subscript grammar), and math not at all — it was
//! stashed before escaping.

use std::collections::HashSet;

use crate::error::Error;
use crate::esc::{esc_code, esc_text};
use crate::ir::inline::{parse, CiteItem, Span};

/// Parse then render: the entry the emitters call.
pub fn inline(
    text: &str,
    keys: Option<&HashSet<String>>,
    line: usize,
) -> Result<String, Error> {
    Ok(spans_to_latex(&parse(text, keys, line)?))
}

/// Render spans as one LaTeX fragment.
pub fn spans_to_latex(spans: &[Span]) -> String {
    render(spans, Mode::Text)
}

/// Which escaper a `Text` run under this span gets.
#[derive(Clone, Copy)]
enum Mode {
    /// Prose: `esc_text`.
    Text,
    /// `\texttt{…}` content: `esc_code`.
    Code,
    /// `$…$` content: verbatim, it is math syntax already.
    Math,
}

fn render(spans: &[Span], mode: Mode) -> String {
    let mut out = String::new();
    for span in spans {
        match span {
            Span::Text(t) => out.push_str(&esc(t, mode)),
            Span::Code(v) => {
                out.push_str("\\texttt{");
                out.push_str(&render(v, Mode::Code));
                out.push('}');
            }
            Span::Math(v) => {
                out.push('$');
                out.push_str(&render(v, Mode::Math));
                out.push('$');
            }
            Span::Strong(v) => wrap(&mut out, "\\textbf{", v, mode),
            Span::Emph(v) => wrap(&mut out, "\\textit{", v, mode),
            Span::Cite(items) => {
                // A citation group's parts were escaped as prose when it
                // was parsed, not where it ended up: the reference
                // recursed into `inline_inner()` for them, so a cite
                // stashed inside `$…$` still carries `esc_text` output.
                let parts: Vec<String> = items.iter().map(cite_item).collect();
                out.push_str(&parts.join(", "));
            }
        }
    }
    out
}

fn wrap(out: &mut String, cmd: &str, v: &[Span], mode: Mode) {
    out.push_str(cmd);
    out.push_str(&render(v, mode));
    out.push('}');
}

fn cite_item(item: &CiteItem) -> String {
    match item {
        CiteItem::Key { author, key } => match author {
            Some(a) => format!("{}~\\cite{{{}}}", render(a, Mode::Text), key),
            None => format!("\\cite{{{key}}}"),
        },
        CiteItem::Plain(v) => render(v, Mode::Text),
    }
}

fn esc(text: &str, mode: Mode) -> String {
    match mode {
        Mode::Text => esc_text(text),
        Mode::Code => esc_code(text),
        Mode::Math => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tex(s: &str) -> String {
        crate::notes::clear();
        inline(s, None, 1).unwrap()
    }

    #[test]
    fn prose_code_math_and_emphasis() {
        assert_eq!(
            tex("**a `b_c` at $x^2$**"),
            "\\textbf{a \\texttt{b\\_c} at $x^2$}"
        );
    }

    #[test]
    fn citation_renders_with_its_author() {
        let keys: HashSet<String> = ["k".into()].into();
        crate::notes::clear();
        assert_eq!(
            inline("[Snodgrass: `k`]", Some(&keys), 1).unwrap(),
            "Snodgrass~\\cite{k}"
        );
    }
}
