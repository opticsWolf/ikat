A three-page fixture for the render tests.

The render tests need a small PDF whose pages hold visibly different content, so that a tile placed on an overview sheet can be told apart from its neighbours by eye and the vector N-up check has something worth keeping vector. The three pages below differ in shape as well as in words: the first is dense running prose, the second opens with an indented quotation and a numbered sequence, the third is a run of very short paragraphs with a ragged right edge and a closing block of ordinary text. The generator rebuilds the PDF from this file and fails if the page count or the file size drifts, so the fixture cannot silently become something other than what the tests assert.

This page is prose only. A page of running text is the norm for the export path: the rasteriser gets a paragraph block, a hyphenation pattern or two, and a lot of white space. That white space matters here. It is what makes the transparent-background test meaningful, because the gaps between the tiles and the cells must come from the sheet and not from the page, and it is what the vector overview must keep vector, since a page of glyphs that had been rasterised would be an image object rather than text. A page of plain prose is also the cheapest thing to rasterise and the easiest thing to compare against, which is why it comes first.

The paragraph continues with clauses about the page spec: single pages, ranges, an open start or an open end, and the word that selects every page. The order is the order the caller wrote, and a repeated page is deliberately rendered twice, because an overview may want the same page twice and there is no reason to forbid it. Whitespace around an item is ignored, so a spec read from a shell variable with spaces in it behaves the same as a hand-typed one. Nothing on this page needs a diagram, a plot or a figure; a fixture with figures would weaken the assertion that the vector overview holds no raster image, because the source pages would carry an image even when the overview itself rasterised nothing at all. A fixture without figures also keeps the file small, and the file is committed, so its size is not a detail.

Numbers are printed at a fixed resolution: a page is measured in points, seventy-two to the inch, and a tile at a hundred and fifty dots per inch is the page's point size multiplied by a hundred and fifty over seventy-two. The rasteriser rounds each dimension to whole pixels, which is why a page that measures five hundred and ninety-five points across comes out as twelve hundred and forty pixels rather than twelve hundred and forty and a sixth. Nothing about that arithmetic is interesting in itself, but the tests pin it, so a change to the rounding rule is a change the suite notices.

An overview sheet is a grid: a gap around the border, a gap between the cells, and one cell per page, sized to the largest page on the sheet. The sheet's own size is the sum of the cells and the gaps, so a sheet of three pages in two columns is two cells wide and two cells tall even though the last cell is empty. That is deliberate. If the last sheet were shrunk to fit its pages, a multi-sheet overview would produce pictures of different sizes, and a set of overview pictures is meant to be viewed as a set. The same reasoning applies to the vector sheet, where the page size is the sum of the cells in points.

One more paragraph, so this page overflows a little and the page break lands where the generator expects it rather than halfway into the next section. Page boundaries in a fixture are allowed to be approximate in the sense that the file is committed and verified; they are not allowed to drift silently, which is why the generator checks the count and the size after every run. If the wording below changes enough to push the document to two pages or four, the generator says so, and the fix is to adjust the words rather than to bump the expected count. That rule keeps the fixture honest: the file is the input the tests measure, and nothing else measures anything.

The vector sheet takes a different route to the same grid. Instead of rendering each page to pixels and compositing, it opens a new, empty document, creates one page per sheet at the size the grid implies, then copies each selected page into that document as a form object and scales it into its cell with a transformation matrix. A form object is a content stream that a page can draw like any other object: its text stays text, its rules stay rules, and the file that comes out is a normal PDF that any viewer will open, search and print. Nothing about the copy rasterises the page, which is the whole point of offering the format at all.

That route has consequences worth naming. A copied page keeps its fonts and its drawing operators, so the new file grows with the pages it carries rather than with their pixel dimensions, and a page that is text-only adds a few kilobytes to a file that a raster overview of the same pages would have measured in megabytes. It also means the sheet is resolution-independent: the same file can be printed, zoomed, or rendered again at any size without a second loss. The trade is that a form object is a whole page, so a cell cannot crop or clip it, and the scale has to fit the page into the cell rather than fill the cell, which is why tiles keep their aspect ratio instead of stretching to the grid.

A sheet of a raster overview is one image file, so it is encoded once, at the end, after every tile has been placed. That is the right order for the encoders in use: the png and webp writers are lossless and the jpeg writer takes a quality, and in all three cases the pixels handed to the encoder are the pixels that land in the file. Composing first also means the background is part of the image rather than something a viewer has to supply, which matters for a transparent sheet, where the background is not a colour at all but an absence of one: the canvas starts fully transparent, the tiles are drawn with their own alpha, and the gaps stay as the sheet's answer to what is behind them.

Both routes share the same options and most of the same code. A format choice, a tile width, a gap, a background, a quality, an output path and the library lookup are the same for a png sheet as for a pdf one, and the difference is confined to the last step: compositing to a canvas and encoding, or building a document and saving it. That is why the two sheets are tested against the same fixture: three pages, a gap, a grid, and a check on the file that came out, with the raster path checked for pixel sizes and magic bytes and the vector path checked for page count and for the absence of an image object.

The second page opens with an indented quotation, which shifts the measure and with it the silhouette of the ink on the page.

> A block quote is the cheapest way to give a tile a silhouette of its own. It changes where the ink sits without changing what the ink is made of, and it costs the fixture nothing in fonts or in size.

What follows is a numbered sequence, which the weaver renders as paragraphs with hanging labels rather than as an environment:

1. the page spec is parsed before the library is touched,
2. a spec error is a value error in Python and exit 1 on the command line,
3. a missing library names the places the lookup looked and how to fetch the library,
4. a raster sheet composes its tiles onto one canvas and encodes once per sheet,
5. a vector sheet copies each page as a form object and scales it into its cell, so text stays text and rules stay rules.

After that, a short paragraph in ordinary type, so the page does not end on a list. The labels above hang into the left margin, which is another small difference of shape, and the quotation is set narrower than the column, which is a larger one. Neither of them introduces a new typeface: the sheet is still set in the body family at the body size, and the only thing that changed is where the lines start and how wide they are.

The last thing this page needs is a paragraph long enough to carry the page over into the third one without leaving a gap. A gap would be fine in a manuscript and is fine in this fixture too, but a page that ends with a third of its column empty looks like a mistake in a thumbnail, and thumbnails are exactly what an overview sheet is. So the paragraph runs on: it says that the lookup order is explicit, then the environment variable, then the executable's directory, then the installed package directory, then a vendor directory found by walking up from the working directory, and finally the system library path. Each of those is a directory or a library file, and the first hit wins. When nothing is found, the message lists every place that was tried, which is the only useful thing a missing library can say.

The third page is a run of short paragraphs. Each one ends well before the right edge of the column, so the page has a ragged, gappy texture that no other page here has.

Short paragraphs are common in manuscripts: bullet lists that the weaver renders as paragraphs, figures with captions, equations with explanations between them. They are also the case a rasteriser handles worst and a vector copier handles best, because a page of short paragraphs has a lot of white between the runs of ink, and white between the runs of ink is what a lossy encoder spends its bits on. A png of such a page is small, a webp of it is smaller, and a jpg of it is smaller still and slightly wrong around every glyph. A pdf of it is the original page again, with nothing spent and nothing lost, which is why the vector route is offered at all rather than only as a curiosity.

This one is a single sentence.

This one is two sentences, and the second is shorter than the first.

This one mentions a number, 42, and a fraction, 0.5, and a date, 2024.

This one quotes a phrase, "a form object and a scale", which is what the vector sheet actually puts on the page.

This one is a list without labels: a raster sheet, a vector sheet, a page spec, a lookup order.

The run continues for a few more paragraphs, because a page with five short paragraphs and nothing else would look like a mistake rather than like a fixture.

This one is a sentence with a semicolon; the clause after it is shorter.

This one names a few files: a page, a sheet, a loop, and a lookup.

This one asks a question, and answers it in the same breath.

This one is a list without labels: a raster sheet, a vector sheet, a page spec, a lookup order.

This one is long enough to wrap once, and no longer.

This one is short.

This one repeats the word sheet: sheet, sheet, sheet.

This one is a sentence about a sentence.

This one counts down: three, two, one.

This one counts up: one, two, three.

This one is a warning that nobody needs.

This one is a footnote that is not a footnote.

This one mentions the weather, which has nothing to do with rendering.

This one mentions a colour, #f4f4f4, and a gap, sixteen points.

This one is a sentence with a list of four things: tiles, gaps, cells and sheets.

This one is a sentence with a list of three things: png, webp and jpg.

This one is a sentence with a list of two things: raster and vector.

This one says nothing twice.

This one is the last of the very short ones.

This one begins again, because the page was not full.

This one repeats a word for rhythm: tiles, tiles, tiles.

This one is a sentence with an aside, like this one, in the middle.

This one ends with an ellipsis...

This one has a dash, which is a hyphen with ambitions.

This one has a colon: and nothing after it.

This one has an apostrophe, and it's fine.

This one has a number in the middle, 7, and a second, 8.

This one is a sentence that could have been shorter.

This one is a sentence that could have been longer, but was not.

This one mentions an option, --per-sheet, and a default, every selected page.

This one mentions a page, nine, and a count, three.

This one mentions a sheet, the second, and a suffix, -02.

This one mentions a format, webp, and a reason, it is lossless.

This one mentions a format, jpg, and a reason, it is not.

This one mentions a raster, a canvas, and an encoder, in that order.

This one mentions a vector, a form object, and a matrix, in that order.

This one is one of a run.

This one is two of a run.

This one is three of a run.

This one is four of a run.

This one is five of a run.

This one is six of a run.

This one is seven of a run.

This one is eight of a run.

This one is nine of a run.

This one is ten of a run.

This one is the eleventh and it stops the run.

This one is a sentence about the run itself.

This one is a sentence about the page, which is half full.

This one is a sentence about the column, which is fuller than the page.

This one mentions a margin, a measure, and a break.

This one mentions a filter, metrically compatible or not.

This one mentions a codepoint, U+00E9, and a ligature, fi.

This one is a sentence with two clauses, and the second one is the one that matters.

This one is a sentence with one clause.

A paragraph of this length sits between the short run above and the closing block below, and it carries enough words to fill three or four lines of the column at the body size. It exists to keep the transition gradual: the page gets wider, then wider again, and then returns to full measure without a jump.

Finally a closing block of ordinary prose, so the last page ends on running text rather than on a list, and the fixture ends on a full page rather than a nearly empty one. The words here are ordinary: the fixture is committed once, verified by the test suite on every run, and regenerated only when the template that produced it changes. That last property is the useful one, because it means the tests measure the renderer and not the machine that generated the input, and a fixture that changes with the machine would be worse than no fixture at all.

The closing block runs to two paragraphs because one would leave the column short. The second paragraph says the obvious thing: a fixture is an input, an input is committed, and a committed input is the only kind a test can compare against a year from now. It also says something less obvious: the fixture is the only file in the render tests that was made by the rest of ikat rather than by the render code itself, so it is the one place where the text path and the pdfium path meet on disk. A page that the weaver produced and the rasteriser then drew is a round trip, and a round trip is worth pinning in bytes.

A third and last paragraph, for the same reason as the second: the column was short. It says that the fixture is regenerated by a script, that the script checks the page count and the size, and that the check is the only thing standing between a committed file and a file that quietly stopped describing what the tests think it describes. If the check ever fails, the fix is to look at what changed, not to relax the check.
