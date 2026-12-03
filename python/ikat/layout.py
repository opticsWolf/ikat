"""Auto-layout (M7.1): measure floats, suggest and apply placements.

Thin wrappers over `ikat._core` (all measuring, policy and Markdown
rewriting lives in Rust, `src/autolayout.rs`). `suggest()` is advisory
— it returns per-fence suggestions, nothing is rewritten. `apply()`
rewrites mermaid-fence and `%% table` attrs in the Markdown for
suggestions with `action == "change"`. Plots ride the caller's hook
(`plot_insert_before`), not md fences, so plot suggestions are
report-only: put the suggested attrs into `plot_attrs` by hand.

Table span/pos advice mirrors the weaver's fit order (column, wider
multi-column spans, landscape page, split): the suggestion names the
span and the placement, and `reason` says which rung fired. A
landscape page is not an attribute — the weaver decides it from the
measured geometry and reports it in `reason` (`pos` is `page`
because that page belongs to the table).
"""

from __future__ import annotations

import json

import ikat
from ikat.document import BuildSpec, spec_from_dict


def suggest(
    md_text: str,
    toml_src: str = "",
    spec: BuildSpec | dict | None = None,
) -> list[dict]:
    """Measure every floatable fence and suggest span/pos/width.

    Each suggestion: `index` (fence ordinal within its kind),
    `kind` (`diagram`/`picture`/`table`/`plot`), `key`, `line`,
    `est_w_cm`/`est_h_cm` (content box, caption excluded),
    `span`, `pos`, `width` (fraction or None), `action`
    (`change`/`keep`), `reason` (one line with numbers).
    Raises `ValueError` on strict-subset or registry errors.
    """
    if spec is None:
        spec = BuildSpec()
    elif isinstance(spec, dict):
        spec = spec_from_dict(spec)
    return json.loads(ikat._core.suggest_layout(md_text, toml_src, spec.to_json()))


def report(suggestions: list[dict]) -> str:
    """One human-readable line per suggestion (`_core.layout_report`)."""
    return ikat._core.layout_report(json.dumps(list(suggestions)))


def apply(md_text: str, suggestions: list[dict]) -> tuple[str, int]:
    """Rewrite fence attrs for `change` suggestions (`_core.apply_layout`).

    Mermaid fences are matched by ordinal; tables by ordinal via
    their pending `%% table` directive (inserted when missing).
    Returns `(new_md, n_changed)`. Plots are skipped (report-only).
    """
    return ikat._core.apply_layout(md_text, json.dumps(list(suggestions)))
