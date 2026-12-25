# WaftMail patches to the vendored rendering crates

The native reader lays mail out with Blitz (html5ever + Stylo + Taffy) and Parley, and draws
it with GPUI. These crates are vendored from their crates.io releases and patched in through
`[patch.crates-io]` in `native/Cargo.toml`. Every change is marked `WAFTMAIL:` in the
source so it can be rebased or sent upstream.

| Crate | Version | Upstream | Licence |
| --- | --- | --- | --- |
| blitz-dom | 0.3.0-beta.7 | https://github.com/DioxusLabs/blitz | MIT OR Apache-2.0 |
| blitz-paint | 0.3.0-beta.7 | https://github.com/DioxusLabs/blitz | MIT OR Apache-2.0 |
| stylo_taffy | 0.3.0-beta.7 | https://github.com/DioxusLabs/blitz | MIT OR Apache-2.0 |
| stylo | 0.25.0 | https://github.com/servo/stylo | MPL-2.0 |
| parley | 0.14.0 | https://github.com/linebender/parley | MIT OR Apache-2.0 |
| parley_engine | 0.14.0 | https://github.com/linebender/parley | MIT OR Apache-2.0 |
| parley_web | 0.1.0 | https://github.com/linebender/parley | MIT OR Apache-2.0 |
| fontique | 0.14.0 | https://github.com/linebender/parley | MIT OR Apache-2.0 |
| taffy | 0.16.1 | https://github.com/DioxusLabs/taffy | MIT |
| harfrust | 0.16.2 | https://github.com/harfbuzz/harfrust | MIT |
| gpui | 0.3.0 | https://github.com/zed-industries/zed | Apache-2.0 |
| gpui_platform_apple | 0.3.0 | https://github.com/zed-industries/zed | Apache-2.0 |
| gpui_platform_windows | 0.3.0 | https://github.com/zed-industries/zed | Apache-2.0 |
| gpui_renderer_wgpu | 0.3.0 | https://github.com/zed-industries/zed | Apache-2.0 |

The reference for every behaviour is WebKit, the engine the current WaftMail reader uses,
then the HTML and CSS specifications. Each change was checked by rendering the same
document with the system WebKit (`scripts/webkit-snapshot.swift`) and natively, and
comparing element boxes (`scripts/box-diff.py`) and pixels (`scripts/compare.sh`).

Tests: `cargo test --release -p blitz-dom -p blitz-paint` for the workspace members, and
`scripts/test-vendor.sh` for parley_engine, parley, parley_web and fontique, whose tests
need development fonts that only ship in the upstream Parley repository, and for harfrust
and taffy, whose crates.io packages have no tests: their unit tests and suites (HarfRust's
shaping tests, Taffy's 7,000 layout fixtures) run from the upstream repository at the
vendored version with the vendored source. Every Taffy test passes. GPUI's own suite needs
Zed's repository (fonts, examples, test-support crates), so `scripts/test-vendor.sh` tests
only WaftMail's glyph position module on its own; the backdrop filters' changes to its scene
are tested through gpui_platform_apple, whose own tests (the Metal renderer's among them) the
script runs in a standalone copy of that crate. Element boxes and the
frame height of the pages in `crates/mail-html/tests/webkit-boxes/` are checked against
WebKit's by `cargo test --release -p waftmail-mail-html --test webkit_boxes`.

Retina (2x) comparisons run on a 1x display, with nothing in the system changed:
- **WebKit.** `scripts/ui-snapshot.swift` and `scripts/webkit-snapshot.swift` take `--hidpi`.
  It sets the web view's device scale factor with `_setOverrideDeviceScaleFactor:`, as
  WebKit's own test runner does on 1x screens. The page is then laid out, snapped and its text
  rasterized as on a Retina screen (`devicePixelRatio` 2, a 0.5px border one device pixel),
  and the snapshot is taken at that resolution. Without it, a scale of 2 only paints the 1x
  page larger.
- **Main window.** A build with the `ui-snapshot` feature takes `--snapshot OUT --scale S`
  (`apps/waftmail/src/ui_snapshot.rs`). It draws the app's own window (`WaftApp`, with the
  sample mailbox and the same arguments as `capture-native.sh`) through GPUI's headless
  platform, with the same Core Text system and the same Metal renderer, off screen, at scale
  factor S (`simulate_window_scale_factor_change`, `capture_screenshot`). It runs the clock
  for 2.5s so animations settle. It lacks what AppKit draws: the traffic lights, the window's
  rounded corners and vibrancy.
- **Script.** `scripts/compare-ui-2x.sh <out> t01` compares the two at 2560×1640, with
  `compare-ui.sh`'s regions scaled. `--scale 1 --onscreen` also captures the on-screen window
  and compares it with the off-screen drawing: they differ only in the traffic lights and the
  four corners (0.08% light, 0.05% dark of the window), and against WebKit both give the same
  numbers less those pixels. With t01, the window differed from WebKit's at 2x in 0.64% (light
  zh-CN), 0.58% (dark) and 0.69% (light en) of its pixels before the font smoothing, image
  sampling and exact layout patches here, and in 0.08%, 0.06% and 0.12% after; side by sides
  (WebKit, GPUI before, GPUI after) are in docs/native-rewrite/screenshots/*-2x.webkit-vs-gpui.png.
- **Reader.** `scripts/compare-2x.sh <theme> [filter] [--scale S]` does the same for the
  reader's 81 samples (`waftmail-reader-snapshot --scale S`, `apps/reader-snapshot/src/headless.rs`).
  At `--scale 1` its native PNGs are byte-identical to `compare.sh`'s.

Two upstream Parley tests check that quantized layout puts baselines on whole pixels, which
WebKit doesn't do (see "Exact metrics for line boxes" under parley below), so they now check
what WebKit does: `quantized_shifted_baselines_are_whole_pixels` became
`quantized_baseline_shifts_are_whole_pixels` (every `vertical-align` shift is still a whole
pixel, so each run sits a whole number of pixels from the root's baseline), and
`quantized_metrics_are_whole_pixels` became `quantized_normal_line_height_keeps_exact_baseline`
(content area and line height whole pixels, baseline at the exact ascent plus unrounded
half-leading). `quantized_fixed_line_height_keeps_exact_baseline` covers fixed line heights.

HarfRust's upstream expectations follow HarfBuzz where WaftMail follows CoreText (see harfrust
below). `scripts/check-harfrust-tests.py` reads the suite's log and lets a shaping test fail
only when both outputs have the same glyphs, clusters, flags, drawn positions and total
advance, so the kerning value merely sits on the other glyph of the pair (45 tests), plus
three named unit tests that check the changed behaviour directly. Any other failure fails it.

## blitz-dom

### Tables
- In fixed layout, first-row percentages include cell padding and borders.
  The available width excludes the gaps. When every track has a positive
  percentage, normalize by the sum of the percentages. Covered by
  `fixed_percentage_columns_include_padding_and_borders`.
- **Automatic table layout** (`layout/auto_table.rs`, `layout/table.rs`). A port of WebKit's
  `AutoTableLayout`: per-column minimum and maximum widths with Auto, Fixed or Percent
  types, spanning cells distributed over their columns, percentage scaling, and
  distribution of the available width in WebKit's order (minimums, then percent, fixed,
  auto, then shrinking auto, fixed, percent). Columns no cell starts or ends at are
  merged as in WebKit. A fixed-width cell's maximum is the larger of its content minimum
  and its width. Empty cells count as width 0. Unit tests are in `auto_table.rs`.
  As in current WebKit, a column has no 1px floor: a cell with nothing in flow (empty, an
  empty `<span>`, only an absolutely positioned or `display: none` child) makes it 0px
  wide, where the 1px floor of older WebKit made a shrink-to-fit table 1px wider; only a
  spanning cell with some width gives its first column a 1px minimum. Auto columns whose
  maximums are all 0 share the width equally, as do columns that hold only empty cells when
  every column does. A cell's minimum and maximum widths are rounded up to 1/64px, as
  WebKit's LayoutUnits are (`ceilToFloat`): two cells holding "a" make a 24.16px table, not
  24.12px. A `display: none` child doesn't make a cell non-empty (it has no box).
- **Collapsed borders** (`layout/table.rs`, `node/element.rs`, `node/node.rs`). WebKit's
  border-conflict resolution (hidden wins, none loses, wider wins, then style, then
  cell/row/row group/column/column group/table precedence) and its device-pixel halving
  of each shared border between the cells either side and the table's outer border. The
  halves are applied as layout borders through `ElementData::collapsed_border`.
- **`<col>` widths and effective columns** follow WebKit's span handling.

- **Anonymous tables** (`layout/construct.rs`, `default.css`). Table parts outside a
  table (rows, cells, row groups, columns) are wrapped in one anonymous table, as browsers
  do (CSS 2.1 §17.2.1), e.g. the rows of `<table style="display: inline-block">`.
- **Anonymous rows and cells** (`layout/table.rs`, `table_parts`; `default.css`). A run of
  children of a table, row group or row that aren't rows (or row groups) there, or cells in a
  row, is wrapped in one anonymous row or cell, as in WebKit
  (`RenderTreeBuilder::Table::findOrCreateParentForChild`): `<td style="display: block">`,
  which email signature generators use for divider lines and responsive mail for stacking
  columns in narrow windows, floated cells, `display: table` cells, `display: block` rows and
  row groups, and non-blank text. Upstream dropped them with all their content. Absolutely
  positioned parts are wrapped too (they are blockified), so they leave an empty column or
  row with its spacing, as in WebKit. `display: contents` children of table parts are
  replaced by their own children, which upstream dropped. A `<form>` the parser put straight
  into a `<table>`, `<tbody>` or `<tr>` makes no box (WebKit's
  `HTMLFormElement::rendererIsNeeded` for demoted forms). The anonymous boxes belong to the
  table root's `anonymous_blocks`, so they are freed when the table is constructed again.
  Checked against WebKit by the `table-parts` page (36 cases).
- **Rows spanned from above** (`layout/table.rs`, `ColumnCursor::place`). A cell starts at
  the first column no `rowspan` from an earlier row occupies.
- **Row heights with `rowspan` cells** (`layout/table.rs`, taffy). As in WebKit's
  `RenderTableSection::calcRowLogicalHeight`, a spanning cell taller than its rows grows
  only the last row it spans (the table sets Taffy's `table_row_spans`, see taffy), where a
  grid shares the extra out. A row followed by one in which no cell starts (an empty `<tr>`,
  or one covered by cells from above) takes the whole cell itself. A `rowspan` stops at the
  end of its row group (`clamp_rowspans`; the column cursor forgets spans between groups).
- **Cell heights** (`layout/table.rs`, stylo_taffy). A cell's `height` is only the least
  height of its rows, with its padding and border added for `box-sizing: content-box`
  (`RenderTableCell::logicalHeightForRowSizing`): a cell with more content grows the row
  instead of overflowing into the rows below. `min-height` and `max-height` don't apply to
  cells, and a percentage height doesn't size the rows of a table of auto height.
- **Overflow of cells** (`layout/mod.rs`). A table's scrollable overflow includes its cells'
  overflow, as in WebKit. Upstream capped it at the table's size, which cut off content
  overflowing a cell at the bottom of the mail and left it out of the scroll width.
- **Marquee** (`default.css`). As in WebKit, an inline-block that sizes like a block: it
  fills the available width less its margins (`inline-size: stretch`; Gecko's
  `-moz-available` doesn't parse here, so it shrank to its text and shared the line), and
  its overflow clips, which puts its baseline at its bottom edge (Gecko aligned it
  `text-bottom`). It doesn't scroll (see Known gaps).
- **Horizontal rules** (`stylo/presentational_hints.rs`, `default.css`). `size` as WebKit's
  `HTMLHRElement` maps it: the height is the size less the 1px borders, also with `color`
  or `noshade` (the spec's halved border widths rounded `size="3"` down to two 1px
  borders), and a size of 1 or less, or one that doesn't parse, drops the bottom border.
  A `color` or `noshade` rule is filled with its colour, as in WebKit.
- **Table height** (`layout/table.rs`). A table's `height` is only its least height: rows,
  cell spacing and borders that need more make it taller (CSS 2.1 §17.5.3, WebKit's
  `RenderTable`). Upstream gave it to the grid as an exact height, which cut the rows off: a
  bar chart of 24px cells with 1px spacing in `<table height="24">` was 24px tall, not 26px.
- **Cell widths with collapsed borders** (`layout/table.rs`). The collapsed borders are
  resolved before the column widths, and a cell's own `content-box` width adds the halves
  of its collapsed borders, not its own borders (`RenderTableCell::borderLeft`):
  `<td width="90">` with 1px borders and 5px padding is 101px wide, not 102px, with the
  automatic and the fixed algorithm (`table-widths` regression page).
- **Fixed layout grows to its columns** (`layout/table.rs`). With `table-layout: fixed` a
  table is at least as wide as its fixed columns, spacing, padding and borders
  (`FixedTableLayout::computeIntrinsicLogicalWidths`): three 102px columns in
  `width="300"` make it 308px. The grid kept the specified width and let them overflow.
- **Captions** (`layout/table.rs` `place_captions`, `layout/mod.rs`, `default.css`,
  `stylo/presentational_hints.rs`; blitz-paint `table_decoration_frame`). Upstream ignored a
  `<caption>` and its text. As in WebKit's `RenderTable::layoutCaption`, captions with
  `caption-side: top` stack above the grid in document order (wherever they are among the
  rows) and the others below it. A caption's containing block is the table's border box:
  an `auto` width fills it less the margins, `auto` margins share what a set width leaves,
  and its margins never collapse but count towards the table's height. The grid's cells,
  out-of-flow boxes and baselines move down by the captions above it; the table's `height`
  applies to the grid. A table is at least as wide as each caption's min-content width plus
  its margins, rounded up to 1/64px (in the automatic algorithm, and by laying a fixed
  table or one without cells out again at that width). The table paints its background,
  borders and box shadows around the grid only (`RenderTable::subtractCaptionRect`); its
  outline and overflow clip include the captions. A caption's `align` sets `caption-side`
  (`top`, `bottom`) and never its text alignment. Captions centre their content as
  `-webkit-center` does (blocks too), and Gecko's rules giving captions in `align="center"`
  tables `auto` margins are gone: WebKit has none. Measured in 33 cases
  (`table-captions` regression page).
- **Inline table baselines** (`layout/table.rs` `inline_table_baseline`). An inline table
  sits on its line by its first row's baseline only if a cell of the row is
  baseline-aligned; otherwise (cells are middle-aligned by default) by the bottom of the
  lowest content of the row's cells (`RenderTableSection::firstLineBaseline`), not by the
  baseline of their text: `text <table style="display:inline-table"><tr><td>cell` makes a
  32px line in WebKit, not 24.6px. Measuring the cells' content takes a layout, so this is
  done only for inline-level tables (`table-captions` page).
- **Table attributes** (`stylo/presentational_hints.rs`, `default.css`). `border`, `frame`,
  `rules` and `bordercolor` map as WebKit's `HTMLTableElement` maps them, measured against
  WebKit in both border models (`table-attributes` regression page): a known `frame` gives
  the table a thin border, solid on the sides it names, and the later of `frame` and
  `border` sets its width; the cells keep the 1px `inset` border a non-zero `border` gives
  them; a known `rules` collapses the borders, keeps the table `outset` under `border` (and
  hidden without one), and decides the cells' borders and, for `groups`, the row groups';
  `bordercolor` only colours the borders. Unknown `frame` and `rules` values are ignored.
  These replace Gecko's UA rules, which hid the table's border for any `frame`, collapsed
  any `rules`, dropped the cells' borders under `frame`, and coloured cells from
  `bordercolor` even when they had no border.

### Baselines (`layout/mod.rs`, `layout/inline/layout.rs`, taffy)
- On macOS 26, a baseline-aligned replaced element without a baseline
  reserves a whole CSS pixel ascent after zoom. Its painted dimensions
  retain their fractions. See the two-scale test in `wide_mail.rs`.
- **Baselines in layout units** (`layout/inline/layout.rs`). A block's first and last
  baselines, which place inline-blocks, table cells and flex items, are cut down to 1/64px as
  WebKit keeps them. An inline-block whose line puts its baseline 17.9895px down sits on
  17.984375px, and a line of two such boxes is 23.921875px tall as in WebKit, not 23.9375px
  (the `layout-units` page).
- **`vertical-align: -webkit-baseline-middle`** (`node/element.rs`, `layout/inline/layout.rs`).
  Stylo drops this WebKit keyword, which email signature generators write in `style`
  attributes. WebKit puts the vertical midpoint of the box's margin box on the parent's
  baseline; native reads the keyword from the `style` attribute (the last `vertical-align`
  there wins) and does the same for inline-blocks, images and inline tables (the
  `baseline-middle` page). The keyword in `<style>` rules isn't read.
- An inline-block's baseline is its last line box's, as in WebKit's
  `RenderBlock::inlineBlockBaseline`; a block without one (no line boxes outside tables)
  sits on its bottom margin edge. A flex or grid container gives its first baseline.
- When a table cell or flex item is measured (a size-only layout), the atomic inlines in
  its lines are laid out fully to find their baselines: a size-only layout stops early for
  a box whose style fixes its size, block, flex and grid containers report no baselines
  from it, and Taffy's cache keeps only sizes. Such an inline-block once sat on its bottom
  edge while measured, so the cell measured several pixels taller than it laid out. A cell
  is measured at its final width, so the final layout reuses the cached result.

### Scrollable overflow of inline content (`layout/inline/layout.rs`, `text/parley/inline.rs`)
- The scrollable overflow of an inline formatting context includes the border boxes of
  its inline boxes, which reach past the line boxes when their font is taller than the line
  height (`line-height: 1` with most CJK fonts) or they have block-axis padding or border,
  and the border boxes and visible overflow of its atomic inlines (CSS Overflow 3 §2.2).
  WebKit counts these in `scrollHeight`, which the reader sizes the mail's frame to, so a
  mail ending in such an inline was cut off by a few pixels, or by its padding. Text directly
  in the block doesn't count (the root inline box isn't a box), nor do margins.
- The fragments of inline boxes (`node::inline_fragments`, `InlineFragment::block_extent`)
  are shared by this and by the painting of inline backgrounds and borders (blitz-paint).

### Inline content holding blocks (`layout/construct.rs`, `layout/inline/build.rs`)
- An inline element holding a block (`<a><div>…</div></a>`, `<font><table>…`) is split
  around its blocks as browsers do (CSS 2.1 §9.2.1.1): its text joins the line before and
  after the block instead of the whole inline becoming a block. Its text keeps its style
  through spans opened in the anonymous blocks. Its background and borders are painted
  only behind its text, never as a box over the blocks.
- A list item without in-flow content keeps one line for its marker (a U+2060 WORD JOINER
  stands in for it).
- List items inside a split inline (`<b><li>…</li></b>`) get their markers and numbers
  from the enclosing container (`layout/list.rs`), since the split inline builds no box of
  its own.

### Inline box edges (`layout/inline/build.rs`, `layout/inline/layout.rs`, `text/parley/inline.rs`)
- An inline box's non-zero inline-start and inline-end edges (margin, border and padding)
  take up their width in the line, as in browsers (`<span style="padding: 2px 8px">`
  badges, padded `<a>` buttons). Each edge is a zero-height Parley inline box glued to the
  inline's content (`parley::InlineGlue`), sized from the computed margin, border and
  padding during inline layout. Its id is the inline's node id with a high bit set
  (`node::inline_edge`). It keeps the line box of an inline without text, takes no part in
  white space collapsing or line breaking, and isn't copied with selected text.
- In an anonymous block holding a split inline's content, the edge is laid out where it
  falls among the block's children (`SplitInlineEdge::position`).
- An inline's fragment boxes include its edges, without its own margin.
- Fragments end before the white space hanging at the end of a line
  (`node::HangingWhitespace`), as in WebKit, so a padded inline's background doesn't
  cover a trailing space.
- **A fragment on a line without text** (`text/parley/inline.rs` `inline_fragments`). An
  inline whose fragment has no glyph run of its own takes the line's first run's metrics, as
  before; on a line with no text at all (an inline holding only an inline-block or image) it
  now takes the content area of its own font at the line's baseline
  (`parley::Layout::style_content_extents`), as WebKit paints it, where it took the whole line
  box. `<font style="background: #fff url(…)">` around a 100px inline-block painted white
  under the whole block; WebKit paints a strip of the font's height at the baseline
  (corpus-random-with-has-6: 0.511% → 0.209% at 1x, 0.507% → 0.207% at 2x, no sample worse).
  Tests: `crates/mail-html/tests/inline_backgrounds.rs`.

### Layout units (`layout/inline/layout.rs`)
- The height of inline content and the position of each atomic inline in it are rounded
  down to 1/64px, as WebKit rounds the boxes it places from its floating-point line layout:
  seven lines 23.8px tall make 166.59375px, not 166.6, and the inline-block on the fourth is
  at 71.390625px, not 71.4. An inline-block whose lines add up to 19.0078px is 19px tall in
  WebKit, so a row of them is too (see "Line boxes where they fall" under parley).
- The min- and max-content widths of inline content are rounded up to 1/64px, as WebKit's
  inline formatting context hands them out (`ceiledLayoutUnit` in
  `InlineFormattingContext::minimumMaximumContentSize`): a line of "text " in bold italic and
  "text" in bold system font at 21.75px is 84.7388px, and the shrink-to-fit boxes around it
  84.75px, not 84.7388 (in `corpus-random-20` that moved a table's right border by a device
  pixel at 2x).

### Text positions (feature `writing-mode`, `resolve.rs`)
- WaftMail turns on blitz-dom's `writing-mode` feature (in `crates/mail-html`), whose
  layout pass keeps text at its unrounded position (`content_box_subpixel_offset`) and
  snaps only box edges to whole pixels, as WebKit does. Without it text sat up to a pixel
  off WebKit's in lines with a fixed `line-height`.

### Device pixels (`document.rs`, `layout/writing_mode.rs`, `layout/table.rs`; blitz-paint `render.rs`)
- `BaseDocument::set_layout_device_scale(S)` makes the layout pass snap box edges to
  1/S CSS px rather than whole CSS px (`round(v * S) / S`, so at S = 1 nothing changes).
  WebKit lays out in 1/64px and snaps each box to device pixels when it paints it, so at
  2x an edge can fall on a half CSS px: a 24.64px block from y = 4 ends at device pixel 57
  there, where whole CSS px made it 58. The collapsed border halves are floored to the same
  device pixels (`adjustedCollapsedBorderWidth` takes WebKit's device scale factor): a 1px
  collapsed border is split 0 + 1 at 1x and 0.5 + 0.5 at 2x, which moves the cells of a
  `border="1"` table by half a pixel at 2x, as in WebKit. The box in which a table with
  captions paints its decorations (blitz-paint) is snapped to the same grid. `crates/mail-html` sets S to the
  display's scale factor (`MailDocument::set_device_scale`) before laying a body out. The
  reader's fit-to-column zoom isn't part of S: a zoomed body snaps to 1/S of its unzoomed
  CSS px, as before. The `taffy::round_layout` path (without `writing-mode`) is unchanged.
  `BaseDocument::layout_rounding_offset` gives how far a box moved in that rounding, for
  painting that depends on where an edge fell before it (collapsed `ridge` borders, see
  blitz-paint). The reader's 81 samples against WebKit at 2x: 19.22% in total, three of
  them at 1% or more, before; 4.89%, none at 1%, after (1x: 5.42% before, 5.25% after).

### Styles
- **Blank legacy colours** (`stylo/presentational_hints.rs` `legacy_color`). A `color`,
  `bgcolor`, `text` or `bordercolor` of nothing but whitespace (`<font color=" ">`) is black,
  as the HTML rules and WebKit make it. Stylo's parser indexes the stripped value and
  panicked, taking the reader down at its first style pass; `<hr color>` goes through the
  same function now.
- **Presentational hints** (`stylo/presentational_hints.rs`). The legacy attributes old
  mail templates use, as WebKit maps them: `font color`, `body text`, `background` on the
  page and table parts, table `border`/`bordercolor` (also on the cells), per-element
  `align`, list `type`. Colours use the HTML legacy colour parser (named colours, hex
  without `#`). `bgcolor` applies only to the body, table parts and `<marquee>`.
- **Explicit line height on macOS 26** (`text/parley/stylo_to_parley.rs`). The
  system reader on 26.7.3 advances each line by a whole number of CSS pixels
  at both display scales. Round down after resolving the element's font size
  and inherited line height. Normal spacing stays font-derived, with a
  whole-pixel baseline on 26. Keep fractional advances on macOS 27.
  The `webkit-reference` dev dependency scopes historical comparisons to
  their recording version on the test thread. Production and live captures
  use the host version. Recheck with `scripts/ci/line-metrics.py`
  when the hosted system image changes.
- **`ui-*` generic families** (`text/parley/stylo_to_parley.rs`). `ui-sans-serif`,
  `ui-serif`, `ui-monospace` and `ui-rounded` map to Parley's generic families. Stylo
  parses them as names.
- **No `BlinkMacSystemFont` alias.** That name is Chromium's, and WebKit treats it as an
  unknown family.
- **The default font only when no family is available** (`text/parley/stylo_to_parley.rs`).
  A `font-family` list without a generic family ends with Parley's `DEFAULT_FONT_FAMILY`,
  not `serif`, so characters the listed fonts lack take the platform's fallback for them, as
  in WebKit and Chromium: → in `font-family: Helvetica` is Lucida Grande, not Times New
  Roman. The default font (Times) still applies when none of the families exists. The font
  metrics provider (`ex`, `ch`) still ends its query with `serif`, where only the first
  font found matters.
- **`:has()`** (`stylo/prefs.rs`). Stylo parses and matches it only with
  `layout.css.has-selector.enabled`, which WaftMail turns on: WebKit applies
  `.w2:has(> span[style*="color"])`, and four generated samples with `:has()` rules now
  match it (7.8% of pixels differed, now 0.2%).

### List items and `display: contents` (`layout/construct.rs`, `layout/inline/build.rs`, `text/parley/inline.rs`)
- WebKit 21624 puts the initial marker before a table or block image
  on a full line. A block that starts a split inline can collapse its
  margin through the start of the item. Later engines follow the rules below.
- A list item with an outside marker whose content puts nothing on a line has a line for the
  marker: nothing, or empty inlines, comments, collapsible white space and elements not
  rendered (`<li><font></font></li>` is a line tall in WebKit). An item with only an empty
  block (`<li><div></div></li>`) has none, as there.
- Where the outside marker goes when the item's content doesn't begin with a line, as WebKit
  decides it (`MarkerHost` in `layout/construct.rs`, `place_outside_marker`). WebKit looks for
  the first line by descending into the first in-flow blocks (skipping floats and out-of-flow
  boxes, and into the block an inline begins with), stopping at a table or replaced element.
  Without one, the marker goes into the first block that makes no line (empty, or holding only
  white space or empty inlines). That block gets a line with just the marker: it takes no
  height, but the block's top and bottom margins no longer collapse through it, so
  `<li><p></p><table>` puts the table a paragraph margin lower (has-3 sample, 15px). A run of
  empty inlines directly in the item gets a full line instead (`<li><span></span><p></p>`).
  With no such block (the item begins with a table or image), the item gets that collapsed
  line ahead of its content, so the first child's top margin stays inside the item.
  `<li><div></div></li>` is 0px tall in both, but no longer collapses its margins through.
- The marker is drawn on that line (blitz-paint `marker_line_host`): aligned with the
  baseline of the first line of the block the content begins with (`<li><h2>`), or of a line
  in the item's font for a line holding just the marker. Before, it stood at the item's top
  with its own font's baseline whenever the item wasn't an inline formatting context itself.
- Outside `disc`, `circle` and `square` markers are shapes drawn as WebKit 625
  draws them (`RenderListMarker`), not the bullet glyphs of a font (`layout/list.rs`
  `ListItemLayout::marker_ascent`, blitz-paint `render.rs` `draw_marker`). With A the
  ascent of the item's first available font (as WebKit's `FontMetrics::ascent`), the shape
  is `(A * 2 / 3 + 1) / 2` wide and tall, its left edge `round(A) * 2 / 3 + 7` px (integer
  division) before the item's border box, its top `A / 2` above the line's baseline: a
  filled ellipse, a 1px stroked ellipse or a filled square, in the item's text colour.
  Measured on WebKit's 2x drawing of the translation sample (SF at 14.5px, A = 14.0186): a
  disc 10.32 device px across with its centre at x = 17.174 (the formula: 10.35 and 17.173);
  the font's bullet was 9.73 device px across, centred at 19.86. The disc and circle are
  paths, not rounded quads, since a painter snaps a quad to device pixels and WebKit's
  ellipse keeps its fractional edges. Inside markers keep the glyph.
- The text of a `display: contents` element is set in the element's style (font, size, weight,
  colour), without its `vertical-align`, also when it sits in a split inline: the element has
  no box, but its text inherits from it. Upstream set it in the enclosing inline's style.
  Inline backgrounds look through such elements to the inlines around them.

### Images (`net.rs`, `document.rs`, `layout/damage.rs`)
- A damaged PNG shows the rows that decode, and the rest stays transparent. An
  undecodable image gets a blank stand-in of up to 64 MiB, so the layout keeps its size.
- Every image request (`<img>`, SVG `<image>`, `background-image` and `mask-image` layers)
  carries Fetch's default `Accept` for the "image" destination,
  `image/png,image/svg+xml,image/*;q=0.8,*/*;q=0.5` (`net::image_request`). Upstream sends
  every request without one, so a net provider cannot tell a picture from a font or a
  style sheet. The mail reader's provider (`crates/mail-html/src/net.rs`) uses it as a
  Content Security Policy's `img-src` does: remote pictures may load, remote fonts and
  style sheets never. Test: `net::tests::image_requests_advertise_images`.
- Pictures decoded from the same bytes share their pixels while any document still shows
  them (`net::shared_decodes`). The mail reader shows each message of a conversation in its own
  document, and a sender's logo or banner often repeats in every card; upstream decodes it
  again for each document and keeps one copy per document. The table holds only weak
  references, keyed by the length and two 64-bit hashes made with keys drawn for the run, so a
  mail can't make one picture pass for another. It keeps nothing alive: an entry goes once no
  document holds the pixels. Within one document Blitz already asks once per address
  (`pending_images`). Test: `net::tests::equal_pictures_share_their_pixels_while_shown`.

### `srcset`, `sizes` and `<picture>` (`srcset.rs`, `mutator.rs`, `layout/mod.rs`, `config.rs`, `document.rs`, `node/element.rs`, `iframe.rs`)
Upstream loads an `<img>`'s `src` only and ignores `srcset`, `sizes` and `<picture>`, so a
mail with a 2x picture showed the blurry 1x one on a Retina display and a picture offered
only in `srcset` showed nothing. `srcset.rs` chooses the source as WebKit does
(`HTMLSrcsetParser.cpp` `pickBestImageCandidate`, `HTMLImageElement::bestFitSourceFromPictureElement`):
- `srcset` is parsed by the HTML standard's algorithm (`x`, `w` and `h` descriptors, URLs with
  commas, invalid candidates dropped). An `<img>`'s `src` is a further candidate at density 1
  unless a candidate has a `w` descriptor.
- A `w` candidate's density is its width over the source size: `sizes` is parsed and evaluated
  with stylo's `SourceSizeList` (the first media condition that matches, else the last length,
  `100vw` without one; `calc()`, `em`, `vw` work as in WebKit).
- Candidates are ordered by density, and the first at least the display's density wins (the
  last if none is); among equal densities, the first written.
- In a `<picture>`, each `<source>` before the `<img>` is tried in order and skipped when its
  `srcset` is empty, its `media` doesn't match, or its `type` is one this build can't decode
  (PNG, JPEG, GIF, WebP, BMP, ICO, SVG with the `svg` feature; WebKit also decodes AVIF and so
  takes an `image/avif` source that is skipped here).
- The picture's natural size is divided by the chosen density, as WebKit's
  `imageDevicePixelRatio` (a 2x candidate 400 px wide lays out 200 CSS px wide).

The display's density is `DocumentConfig::image_pixel_density` (default 1). The choice is made
once, when the `<img>` is added (or its `src`/`srcset`/`sizes` changes), against the viewport
the document was created with: the mail reader creates it as wide as its column, as the app's
frame is. Unlike WebKit, the choice is not made again when the window moves to a display with
another scale or is resized; a body made afterwards chooses for the new display.
Media queries in `sizes`/`<source media>` are evaluated at the viewport's own scale (the
reader's is 1), so `(min-resolution: 2dppx)` doesn't match on a Retina display, where WebKit
would match it. Tests: `srcset::tests::*` and `crates/mail-html/tests/webkit_srcset.rs`, which
checks the URLs requested and the pictures' sizes against WebKit at 1x and 2x.

### Pictures that don't load (`broken_image.rs`, `net.rs`, `mutator.rs`, `document.rs`, `resolve.rs`, `layout/mod.rs`, `node/element.rs`)
Upstream's image handler drops the error a net provider reports (`NetHandler::error` keeps its
default, which does nothing), so a picture that failed to load stayed pending for ever; it now
reaches the document (`ResourceHandler<ImageHandler>::error`), which also forgets the request.
Upstream gives an `<img>` without a picture no box at all. WebKit shows its alt text in an
outlined box (`RenderImage::setImageSizeForAltText`, `paintReplaced`), and mail is full of
missing pictures (an unknown `cid:`, an expired tracking image, a server that is down). The
element keeps a `BrokenImage` (`ElementData::broken_image`) that says which of WebKit's two
cases it is:
- **Refused**: nothing was requested. No usable `src` (`<img alt>`, `src=""`, an invalid URL),
  or the net provider refused the URL before any request, reporting it with
  `broken_image::refusal` (the mail reader's does for what the frame's CSP refuses: a `cid:`
  the mail has no part for, `http:` and other schemes, remote pictures while blocked).
- **Failed**: the load started and failed, or the bytes are not a picture. Any other error.

While a picture is loading nothing changes. Measured in a WKWebView with the reader frame's
CSP (`crates/mail-html/tests/webkit-boxes/broken-images.html`, 23 cases):
- The box is the alt text's width, rounded up and at most 1024px, by the primary font's
  height (rounded ascent plus rounded descent, at most 256px), each plus 4px. The alt text is
  the `alt` attribute, or the `title` with no `alt` attribute (`alt=""` shows nothing).
- Refused: that box, with its ratio when only one side is given (`width=200` makes it
  200×76.36); no room without alt text.
- Failed: at least 20×20 (the 16px icon and the padding), with a square ratio (`width=200`
  makes it 200×200).
- The alt text is laid out (once per restyle of a broken `<img>`, in `resolve.rs`) with the
  element's style on one line; the primary font's metrics come from an "x" in that style, as a
  fallback font for some of the text doesn't change them.

blitz-paint draws it (`render/broken_image.rs`).

### Ruby (`layout/inline/ruby.rs`, `layout/inline/layout.rs`, `stylo/prefs.rs`, `assets/default.css`)
- WebKit 21624 rounds the base font ascent, the annotation font extents
  and the previous line's content descent before placing ruby. Fractional
  annotation heights below describe the newer engine.
- **`<ruby>` annotations over their bases, as WebKit lays them out.** Stylo's
  `layout.css.display-ruby.enabled` is on, so `<ruby>` and `<rt>` get their UA displays
  (before, the reading was plain inline text beside the characters). A ruby is an atomic
  inline whose own line holds its bases. Each `<rt>` annotates the base before it.
  - **Pairs.** A pair is as wide as the wider of its base and annotation. Both are spread
    `space-around` over that width (`parley::Layout::distribute_space_around`).
  - **Overhang.** A wider annotation overhangs plain neighbours by up to half its font size,
    but not another ruby or the block's edge. The ruby's box includes the overhang, as
    WebKit's does.
  - **Annotation box.** It is as tall as its fonts' content area: the first available font
    and the fonts the text is set in, with Hiragino's text box descent. It sits on the top of
    the base's content area (the ruby font's exact ascent above the baseline).
  - **Line growth.** The line grows for the annotation through
    `parley::Layout::set_inline_box_annotation`.
  - **UA styles.** `<rt>` takes WebKit's computed style: `line-height: normal`, no `ruby`
    glyph variants, and none of Gecko's Chinese-only sizes and alignment.
  - **Tests.** Measured with range rects on macOS 27: the `ruby` WebKit boxes page passes at
    0.1px, and the multilingual sample went from 2.71% to 0.57%.

### Documents that move between threads (`html.rs`)
- `HtmlParserProvider: Send + Sync`, so a `BaseDocument` (which holds an
  `Arc<dyn HtmlParserProvider>`) can be built on one thread and used on another; with stylo's
  `FontMetricsProvider: Send` (see stylo) the mail reader's documents are `Send`. Every parser
  provider is a unit struct.

### Selection highlight (`selection_paint.rs`, `document.rs`, `lib.rs`)
- **A highlight computed by the embedder.** WaftMail selects text with its own engine
  (`crates/mail-html/src/selection.rs`), which follows WebKit's selection rules and paints
  as WebKit does. Upstream's `TextSelection` highlights only the selected glyph runs.
  `BaseDocument::selection_paint` holds per-node rectangles in CSS px from each node's
  border box, in two groups. Each group is drawn where WebKit draws that part:
  - `under_text`: the selected part of each text box over its line's selection height, and
    the gaps at either end of a line.
  - `over_content`: a selection root's block gaps and the tint over a selected image.
- When `selection_paint` is `None`, nothing changes.
- **Checks.** The highlight was compared with WebKit's, pixel by pixel. The tool is
  `selection-snapshot` in `apps/reader-snapshot`, and the cases are the recorded selections
  in `crates/mail-html/tests/webkit-selection/`.

### Styles before the first layout (`resolve.rs`)
- `BaseDocument::resolve_style_at(now)` does the style part of `resolve_frame`: messages,
  pending device changes (a new viewport), then the style traversal. It builds no boxes and
  lays nothing out. The mail reader's dark layer 2 reads and edits computed colours only, so
  when no style sheet can tell the viewport's height apart, it runs on these styles and the
  body is laid out once, after it, instead of once before and once after
  (`MailDocument::layout`). On the complex sample in dark mode this took the headless open
  from 29.9 to 26.4 ms (median of 15, scale 2).

## stylo_taffy
- `TaffyStyloStyle::border_override` holds the collapsed-border halves of table cells.
- A table cell's `height` is its minimum height, and its `min-height` and `max-height` are
  ignored (`TaffyStyloStyle::is_table_cell`, `convert::table_cell_min_height`; see Tables).
- `TaffyStyloStyle::split_inline` gives the block box standing in for a split inline no
  margin, border or padding.
- **Lengths in layout units** (`convert::layout_unit`, `convert::number_line_height`).
  WebKit keeps box geometry in 1/64px layout units and converts a length to one by cutting
  it toward zero (`LayoutUnit(float)`). So does `convert::length_percentage` now, for widths,
  heights, margins, paddings and insets, and Blitz for `border-spacing`. A unitless
  `line-height` multiplies the font size as a layout unit and is cut too
  (`RenderStyle::computeLineHeight`; Parley's `LineHeight::resolve` does the same). A
  percentage or length `line-height` stays exact, as in WebKit, which computes a percentage
  to a fixed length.
  - **Example.** An `<h3>` in 14.5px text is 16.965px. Its `1em` margins are 16.953125px and
    its `line-height: 1.7` lines 28.8125px, not 16.965px and 28.828125px. Each such heading
    put what followed it 3/64px lower; the mail of 45 headed tables
    (`corpus-beyond-4000-elements`) ended 2px taller than in WebKit.
  - **Tests.** Measured on the `layout-units` WebKit boxes page, at 0.01px: em margins,
    paddings, widths and heights, number and percentage line heights, inline blocks, table
    spacing and list indents.

## stylo

- **Zoomed borders on macOS 26** (`device/servo.rs`, `values/specified/border.rs`).
  The Mac reader on that system keeps the thin borders of fitted tables a
  CSS pixel wide. Only the minimum changes under zoom below 1. Wider borders
  snap to the device pixel, so a 2px border at 80% on a 2× screen measures
  1.5 CSS pixels. Resolution queries, image selection and painting keep
  the actual display density. Compare the nested-table fixture at both scales.
- **Bounded scratch buffers** (`traversal_buffer.rs`, `sharing/mod.rs`, `bloom.rs`).
  GCD workers may exit after a single message. Each traversal owns its buffers
  until the existing destructors clear the entries, even on a different thread.
  Each pool keeps at most eight idle allocations across all workers. Contended
  and unwinding returns free their storage. This removes the permanent per-worker
  allocations from the upstream thread-local caches.
- **Exact font sizes** (`values/specified/font.rs` `FontSize::quantize_font_size`). Gecko
  snaps a computed font size under 1024px to whole 1/60px app units; WebKit keeps it as
  computed. An `<h3>` (`1.17em`) in 14.5px text was 16.9667px instead of 16.965px, so its
  `10.4em` width came out 176.453125px where WebKit's is 176.421875px. Sizes of 1024px and
  more, and under 0.1px, are still quantized as before.
- **`FontMetricsProvider: Send`** (`device/servo.rs`). Upstream asks only `Debug + Sync`, so a
  `Device`, and every Blitz document holding one, can't move to another thread. The mail
  reader builds a body (parse, styles, first layout) on a background thread and hands it to
  the UI thread. Blitz's provider holds an `Arc<Mutex<FontContext>>`, so the bound costs
  nothing. Together with `HtmlParserProvider: Send + Sync` (blitz-dom) this makes
  `waftmail_mail_html::MailDocument` `Send`.

## blitz-paint
- Collapsed table borders are painted after the cells, centred on each edge, weaker
  borders first, with dashed, dotted and double styles. Cells in the collapsing model
  don't paint their own borders. As in WebKit, a collapsed `inset` is drawn as `ridge` and
  `outset` as `groove`, every collapsed border shaded as if it were a cell's left or top
  edge, its outer half rounded up to whole device pixels (measured for 1-6px borders in
  all four styles). The halves meet at the first device pixel edge at or after the middle
  of the border where layout put it before rounding (`BaseDocument::layout_rounding_offset`),
  clamped to the rounded border: a 1px border is all outer half at 1x, and at 2x one device
  pixel of each when its cell edge fell on a device pixel's start or past its middle, all
  outer half otherwise. That is how WebKit draws the 16 edges of the `corpus-zebra-table`
  sample at 2x (1px `inset` cells in an `outset` table); its 2x difference went from 0.98%
  (both halves everywhere) to 0.003%, and the wide `border="1"` table of fixture 13 from
  0.44% to 0.002%.
- **Inset and outset shading** (`render/border.rs`). WebKit's (`calculateBorderStyleColor`),
  not Chrome's: a colour no darker than `#202020` has both edges moved up a step (black
  draws `#545454` and `#a8a8a8`); otherwise the darker edge is darkened and the lighter
  edge lightened unless the colour is lighter than `#ebebeb`. Chrome keeps most colours
  as they are on the lighter edge. Measured for 40 colours, all within one level.
- **Inline box backgrounds and borders** (`render/inline_box.rs`), painted per line
  fragment behind the text, outer inlines first, as in browsers: the content area of the
  inline's font plus its vertical padding and border, its horizontal padding and border on
  its first and last fragments (`box-decoration-break: slice`), with `border-radius` and
  every border style. Replaces upstream's per-run background fill, which covered no padding
  and drew no inline borders. The fragments come from blitz-dom's `node::inline_fragments`,
  which the scrollable overflow of inline content uses too.
- A fragment of an inline with a background image paints its whole background (colour and
  image layers, `draw_background`) in the fragment's box, as WebKit paints each fragment; one
  without an image fills the colour as before. Upstream filled only the colour, so
  `<font style="background: #fff url(half-transparent blue)">` came out white where WebKit
  shows light blue. On the reader's 82 samples (headless, with the fragment change above in
  both): total 3.85 → 2.77 at 1x and 3.58 → 2.50 at 2x, 16 samples better (corpus-random-2
  0.295% → 0.016%, with-has-5 0.195% → 0.001%, with-has-6 0.209% → 0.062%), none worse.
- A split inline doesn't paint its own box.
- **Rounded images** (`render.rs`). A replaced element with `border-radius` is clipped to
  the curve of its content edge (css-backgrounds-3 §5.3), raster and SVG images alike, so
  an avatar with `border-radius: 50%` is round, as in WebKit. Upstream clipped only when
  `object-fit` made the image overflow its box, and to a square box. GPUI clips to
  rectangles, so `crates/mail-view` draws a quad or image under a rounded clip with the
  clip's radius at each corner it reaches (the same drawing when it fills the corner).
- **Pictures that don't load** (`render/broken_image.rs`), as WebKit's
  `RenderImage::paintReplaced` draws them. A device pixel is the paint scale times the
  document's `layout_device_scale` (the embedder may paint in CSS px and let the display
  scale up):
  - a `#c0c0c0` outline one device pixel wide, just inside the content box, snapped to device
    pixels, when the box is more than 2px each way. WebKit clips its four strips to the
    image's rounded box, so they thin out into the frame's 6px `border-radius`; here each
    strip is a polygon already cut to the corner ellipses (`outline_strips`), because an
    embedder's painter may clip to rectangles only. A unit test checks the coverage against
    WebKit's pixels at a corner;
  - for a failed load, a broken-image icon (16 CSS px) like WebKit's, centred in the box less
    the outline, when it fits there. It is drawn as vector shapes (`draw_icon`: a blue frame,
    a white ring, a blue square and a white "?"), not from WebKit's pixels, so it is sharp at
    any scale;
  - the alt text in the element's colour and font, its baseline the font's ascent (rounded up
    to a 64th of a px, `LayoutUnit::fromFloatCeil`)
    plus 2px less the outline below the box's top, 2px less the outline in (from the box's
    unrounded place, as WebKit draws text at fractions of a pixel), when it fits in
    the box less the outline (above the icon, when there is one).
- **The embedder's selection highlight** (`render.rs`, `draw_selection_rects`). This is
  blitz-dom's `selection_paint`, drawn in the paint order WebKit uses:
  - An inline root's `under_text` rects are drawn after its inline box decorations and
    before its glyphs.
  - A node's `over_content` rects are drawn after its children and collapsed table borders.
    This puts a selection root's gaps over the backgrounds of the blocks inside it, and an
    image's tint over the image.

## taffy
- **Last baseline of a block container** (`compute/block.rs`): that of its last in-flow
  child that has one, tables skipped (see Baselines above).
- **Table row spans** (`style/mod.rs`, `style/grid.rs`, `compute/grid/track_sizing.rs`). A
  grid container with `Style::table_row_spans` (off by default; blitz-dom sets it for
  tables) gives the extra height of an item spanning several rows to the last row it spans,
  or to an earlier row followed by one in which no item starts, instead of sharing it out
  over the rows (see Tables above). The track sizing functions take the flag for the block
  axis. Taffy's XML fixture loader spells out every `Style` field, so `test-vendor.sh` adds
  the field there before running the suite.

## harfrust
- **`trak` only while the `trak` feature is on** (`planner.rs`), as in HarfBuzz
  (`plan.requested_tracking`), so that a `trak=0` feature turns the table off where
  CoreText doesn't apply it (see parley_engine).
- **Tracking truncated to whole font units** (`aat/trak.rs`). CoreText interpolates between
  the sizes the `trak` table lists, then truncates toward zero; HarfBuzz keeps the fraction
  and rounds after scaling. PingFang SC at 500 and 33px tracks by 8 units, not 9; the system
  font at 14.25px by -24, not -25. Page `tracking-sizes`.
- **Spaces keep their plain advance** (`buffer.rs`, `shape.rs`). WebKit re-sets the width of
  the characters it treats as spaces (U+0020, U+00A0) after shaping, so a kerning pair that
  starts with a space (Arial's and Times New Roman's space+A, space+T, space+Y; Helvetica's
  through its `kern` table) never pulls the next word in, while one that ends with it does.
  Those two characters carry HarfBuzz's `SPACE` fallback type from the start, which
  `fallback_spaces` ignores, and their advance is put back after GPOS, `kerx` and `kern`,
  before tracking, which WebKit's spaces keep. Page `space-kerning`.
- **An adjacent kerning pair's value on the first glyph** (`aat/kern.rs`, used by `kern` and
  `kerx`), as CoreText applies it, where HarfBuzz splits it and moves the second glyph back
  by half. Every glyph is drawn in the same place either way, but the reset above has to
  undo all of a space+A pair and none of an A+space pair. With a skipped mark between the
  two glyphs, HarfBuzz's split stays, so the mark doesn't move.

## parley_engine
- **Line metrics as WebKit reads them** (`platform_metrics.rs`). Ascent, descent and line
  gap follow CoreText's rules per font (hhea versus OS/2 typo metrics, the system UI
  font's cascade metrics). All 29 font families in the line-height fixture match WebKit.
- **Advances of a variable font keep their fraction** (`shape/shaped_text.rs`
  `advance_fractions`, `shape/shaper.rs`, `shape/reshape.rs`). HarfRust gives a glyph its
  advance at the instance's coordinates (`hmtx` plus the `HVAR` delta) rounded to a whole
  font unit; CoreText, whose advances WebKit lays out with, keeps the fraction. The part
  rounded away is added back to each glyph that has an advance. San Francisco Bold (`wght`
  700, half-way between masters) has "e", "f", "n", "y" and others a half unit narrower
  than they were: the h1 "We’re simplifying our plans" at 29px ended 0.064px further right
  than WebKit's, so at 2x "o", "u" and the last "s" were drawn a device pixel to the right of
  WebKit's (glyph x from the reader's scene: 237.0410 against CoreText's 236.9986 for "o").
  Fonts at their default instance have whole advances and don't change. With it the h1's
  glyph positions equal CoreText's to 0.00002px. The 82 reader samples, with and without
  it on the same build: 8562 → 8276 layout boxes away from WebKit's (29 samples closer, 3 a
  little further, by under 0.1px in all); differing pixels 4.63 → 4.38 at 1x (16 better,
  7 worse by at most 0.03 points) and 4.46 → 4.12 at 2x (19 better, 3 worse). The worst,
  fixture-14 (0.23 → 0.30 at 2x), is a table whose column widths now equal WebKit's, while a
  first column 1/8px narrower than WebKit's (Arial, unrelated) moves a 1px border onto the
  other device pixel. Layout costs 1.5–4.8% more (fastest of 30 runs of five large samples).
- **Tracking as CoreText applies it** (`platform_metrics::applies_tracking`,
  `shape/shaper.rs`). On macOS a font's `trak` table is applied to the hidden system UI
  fonts, and to a variable font asked for a `wght` other than that of the instance it was
  created as. WebKit asks fonts found by family name, and fallback fonts, for the CSS
  weight; fonts found by PostScript or full name are left alone. So PingFang SC by name is
  tracked (0.02em) at every weight but 400, `PingFangSC-Semibold` never is, and CJK
  falling back from Arial or Helvetica uses the instance nearest the primary face's
  weight: bold text after a bold face isn't tracked. `FontInstance::named_instance` and
  `FontInstance::instance_weight` carry what that needs. Elsewhere `trak` is applied as
  HarfBuzz does.

- **A fallback at its own instance** (`FontInstance::own_variations`, `shape/shaper.rs`).
  A font marked so is shaped at the coordinates of the instance it was created as, without
  the item's variations (see parley, CJK symbols in the system font).
- **Fallback metrics after the system UI font** (`platform_metrics.rs`). CoreText gives the
  hidden CJK and emoji faces the system font cascades to (PingFang UI, Hiragino's interface
  face, Apple Color Emoji UI) San Francisco's ascent and descent; every other fallback
  reports its own hhea (`.SF` script faces with no line gap: SF Arabic's hhea has one), and
  WebKit makes the line box from them. The CJK Symbols Fallback face keeps its own
  (0.9518em and 0.2409em): a line with `[` or `“` in Chinese text is 19px at 16px. Measured
  with lines of Hebrew, Thai, Arabic, Devanagari, Korean, CJK and symbols after the system
  font at 14.5, 16 and 20px with no `lang`, `zh-CN` and `en`: 135 of 135 match (54 before;
  Thai was 18px instead of 22px at 16px).

- **ICU iterator lifetime** (`webkit_line_break.rs`). The Apple line breaker
  closes each handle on eviction, error or worker exit. Each thread caches at
  most eight language variants, detached from the caller's UTF-16 storage.
- `LineBreaking::WebKit26` keeps single curly quotes and guillemets
  together with adjacent ideographs, retaining the wrapping opportunity
  for double curly quotes. The comparison in `webkit_boxes.rs` covers
  both Han and Hangul pairs.
- **WebKit's line breaking** (`webkit_line_break.rs`, `webkit_break_table.rs`,
  `AnalysisOptions::line_breaking`). With `LineBreaking::WebKit`, soft wrap opportunities
  are found as WebKit's `BreakablePositions` does: a break before each breakable space run
  (taken after it, Parley's convention), after `-` before a digit only when the character
  before is an ASCII letter or digit, WebKit's pair table for U+0021–U+00FF (Chromium's
  table plus nine breaks after `-`), its coarse classes for the rest, then ICU's line
  iterator, the system's on macOS (`libicucore`, the one WebKit uses), ICU4X elsewhere. The
  table is generated from WebKit's source and keeps its BSD notice. Measured against
  WebKit on macOS 27 with min-content and max-content boxes: all 8,836 ASCII pairs and
  26,508 Latin-1 pairs break as in WebKit (386 ASCII pairs differed with UAX #14), and of
  14,720 pairs of 126 representative characters 20 still differ, all a lone combining
  accent at the start of the text (a width difference, not a break). `!“` breaks except in
  `ja` and `de`, as WebKit's ICU does. The default stays `Unicode`.
- **WebKit soft wrap opportunities for GPUI** (`analysis.rs`
  `webkit_soft_wrap_opportunities`, `lib.rs`). The opportunities above, for a whole text in
  one language with a CSS `word-break` and `line-break: auto` (`LineBreak::Strict`, as
  WebKit maps it), without building a layout: GPUI's interface text wraps with them (see
  "Line breaking as WebKit" under gpui). `WordBreak` is re-exported for it.
  `webkit_can_break_before` is WebKit's `canBreakBefore` (`InlineContentBreaker`): whether a
  word broken inside under `word-break: break-all` may have its next piece start with a
  character. GPUI and parley's line breaker use it.
- **Apple Color Emoji as CoreText sets it** (`platform_metrics::apple_emoji_size`,
  `apple_emoji_advances`, `shape/shaper.rs`, `shape/reshape.rs`). Up to 24px CoreText draws
  Apple Color Emoji larger than the font size (1.25 times up to 16px, then 20px at 16px
  rising to 24px at 24px), takes Apple Color Emoji's ascent and descent at that size, and
  gives each glyph its `hmtx` advance plus the face's `trak` value at the font size
  (truncated to a whole unit), scaled to the drawn size and rounded to a whole pixel: 21px
  at 16px, 23px for the hidden UI variant (".Apple Color Emoji UI", whose tracking is
  larger), not 16px. Matches `CTFontGetAdvancesForGlyphs` at every half pixel from 2px to
  60px for both faces, and WebKit's widths and drawn emoji (pixel for pixel, page `emo` in
  the probes) in Helvetica and system-font text. HarfRust's own `trak` is off for these
  faces. Reshaping now turns `trak` off where shaping does, as it should have before.
- **Metrics font** (`FontInstance::metrics_font`, `shape/shaped_text.rs`). WebKit sizes a
  line with `line-height: normal` by the font each character has on its own
  (`TextUtil::fallbackFontsForText`), not by the font a cluster is drawn in: "❤️" (U+2764
  with VS16) is drawn in Apple Color Emoji, but U+2764 alone falls back to Zapf Dingbats,
  so the line stays 18px in Helvetica at 16px, not 26px. A run can take its line metrics
  from another font for this. `CharCluster::leading_is_emoji_presentation` tells such
  clusters apart.

- **Glued inline objects** (`analyzer.rs`, `analysis.rs`). `InlineObject::glue` marks an
  object as an inline box edge, transparent to line breaking: the text's soft wrap
  opportunities are found with each glued object read as a combining mark (UAX #14 LB9),
  then the one at a run of glued objects is placed before its first start edge, or else
  after the run.

- **Text box descent** (`platform_metrics::content_descent`, `FontMetrics::content_descent`).
  WebKit makes a Hiragino face's descent 3px when it is under 3px and the line gap is at
  least 3px, taking the difference from the gap (`Font::platformInit`). So a 15px Hiragino
  text box is 16.2px tall. `line_metrics` keeps the line spacing metrics, which WebKit takes
  before that change; text boxes use `content_descent`.

## parley
- **Whole-pixel baselines for explicit line heights** (`style/mod.rs`,
  `layout/data.rs`, `layout/style_metrics.rs`). The macOS 26 reader uses
  `LineHeight::WholeCssPixels` for the explicit CSS advances from blitz-dom.
  Round ascent and descent before dividing the extra space around the glyphs.
  On the anonymous table fixture the first line then measures 95 CSS pixels
  at both scales. For normal spacing, `WholeCssNormal` applies the same
  rule per font before combining fallback metrics. Other systems retain
  fractional baseline placement.
- **`InlineBox::glue`** passes the above through, for edges pushed by parley_web.
- **`word-break: break-all` as WebKit** (`layout/line_break.rs`
  `mark_break_all_opportunity`, `layout/data.rs`, `layout/mod.rs` `Style::word_break`). A
  `break-all` word that overflows its line is broken inside as WebKit's
  `InlineContentBreaker` breaks it (see the gpui entry "Line breaking as WebKit"): at the
  last position in the word that fits and comes before a character that may start a line
  (parley_engine's `webkit_can_break_before`), even when the line has an earlier soft wrap
  opportunity; without one, at that opportunity; on an empty line, after its first
  character when that one may start a line (in 8-bit text even before punctuation), or else
  at its first character that may start a line ("(((abc" keeps "(((" together). Upstream
  broke such words only at the opportunities of its line breaker,
  which has none between two Latin-1 letters, so a long token kept its line and overflowed
  (or, with the mail body's `overflow-wrap: break-word`, broke at the last grapheme that
  fit, before punctuation too). Its min-content width is its widest character, as WebKit's
  (`simplifiedMinimumIntrinsicWidthBreak`), each character measured on its own as WebKit
  measures it (`layout/data.rs` `alone_advance_delta`, which reshapes a grapheme whose edges
  are unsafe to break): "W" before "-" in 16px Helvetica is 15.11px there, not the 14.83px it
  takes in the line, and the same goes for `overflow-wrap: anywhere`. WebKit's `breakWord`
  search shortcuts aren't reproduced here (the last fitting position is always found).
  Checked against WebKit on the `break-all` page of `crates/mail-html/tests/webkit-boxes`
  (8 texts in blocks 23-120px wide and at min-content, under `break-all`, `anywhere` and
  `break-word`).
- **Lines fit to within 1/64px** (`layout/line_break.rs` `LAYOUT_UNIT_EPSILON`). Content fits
  a line up to WebKit's `LayoutUnit::epsilon()` wider than it, as WebKit's line builder adds
  that to the available width outside intrinsic width computation: at a block's min-content
  width (its "m", 13.33px in 16px Helvetica) "ef" (13.34px) fits a line. Upstream wrapped it,
  so a `break-all` block at min-content had 33 lines where WebKit has 31. Only the fit test
  changes; lines are still aligned in the line's own width.
- **Exact metrics for line boxes** (`layout/style_metrics.rs`). WebKit places every inline
  box from the fonts' exact ascent and descent with unrounded half-leading (its
  `FontMetrics::ascent` is a float). With a fixed or numeric `line-height` that is all;
  measured on the `system-font-cjk` WebKit boxes page (Helvetica 14.5px/1.7 with SF,
  PingFang, Arial and Times spans). With `line-height: normal` the line spacing is the
  rounded sum (round(ascent) + round(descent) + round(gap)), but the baseline is still
  exact: Arial at 16px makes an 18px line with its baseline 14.55px down, not 14px, and
  text, drawn at the baseline rounded to a pixel, a pixel lower than before. A line with a
  fallback font is then a fraction of a pixel taller, as in WebKit (18.72px for `→` in
  Helvetica at 16px). Measured with inline-blocks on the baseline in Arial, Helvetica,
  Georgia, the system font and PingFang SC at 14.5, 16 and 20px, alone and with ✓, ❤️, 😀
  and 中 on the line: 73 of 75 lines match (page `bl` in the probes).
- **Line boxes where they fall** (`layout/line_break.rs`). A quantized layout no longer
  rounds each line's top and bottom, the offsets of `vertical-align: top | bottom` subtrees or
  the height of such boxes to whole pixels. WebKit stacks lines in floating point and rounds
  the boxes it places from them down to 1/64px layout units (blitz-dom does that, see "Layout
  units" there) and glyphs to device pixels where it draws them (GPUI rounds each glyph's
  baseline). Rounding made the row of an inline-block 24.13px tall 24px, so the emoji page
  came out a pixel shorter, and put inline-blocks on lines 23.8px apart up to half a pixel
  off WebKit's.
- **Unitless line heights in layout units** (`style/mod.rs`). WebKit computes a unitless
  `line-height` in 1/64px layout units, rounded down, and a length or percentage in floating
  point: at 14px, 50 lines of `line-height: 1.7` are 1189.84375px tall (23.796875 each), of
  `23.8px`, `170%` or `1.7em` 1190px. Measured on this machine (page `lu`, `lu2` in the
  probes: 101 of 101 boxes exact).
- **WebKit line breaking** (`BuilderOptions::line_breaking`, `set_line_breaking` on the three
  builders) passes `LineBreaking` (see parley_engine) through.
- **The ideographic space doesn't hang** (`layout/whitespace.rs`). WebKit counts U+3000 at
  the end of a line at its full width, so `合　　计` is as wide as `合　　` at min-content.
- **Tab stops** (`layout/whitespace.rs` `preserved_tab_advance`, used by `layout/line_break.rs`,
  `layout/alignment.rs` and the content widths in `layout/data.rs`). A tab under
  `white-space: pre`, `pre-wrap` or `break-spaces` reaches the next tab stop, measured from the
  line's start, as in WebKit's `FontCascade::tabWidth`. Stops are 8 spaces apart; the initial
  `tab-size` is used because Blitz doesn't map `tab-size`. If less than half a space would be
  left, the tab goes on to the following stop. Before this, every tab took one space, so
  tab-aligned columns in plain-text mail (Gmail and Outlook deliver it as a bare `<pre>`) didn't
  line up.
  - The breaker counts the widened advance in the line's x, and so in the line width.
  - Alignment adds the difference as a gap after the tab, on lines that have one, so glyph and
    cluster positions follow.
  - The min- and max-content widths count it from their own line starts.
  - The space is the tab's own shaped advance: the system fonts the reader uses map the tab to
    their space glyph.
  - Positions are counted in visual item order, which is the logical order except in
    right-to-left lines.
  - Measured against WebKit on the tab-aligned plain-text fixture (27, a bare `<pre>`): the
    diff went from 0.41–0.52% to 0.000% at 1x and 2x, light and dark. Text without preserved
    tabs takes none of the new paths.
  - Test: `tests/test_layout.rs` `preserved_tabs_reach_tab_stops`.
- **Emoji after the system UI font** (`shape/mod.rs`). The system font cascades emoji to its
  hidden Apple Color Emoji variant, which WebKit takes for emoji after `system-ui` in the
  stack; it goes right after the UI family. Other stacks get Apple Color Emoji.
- **The font a character has on its own** (`FontSelector::text_font_for`), for the metrics
  font above: the first of the style's families (with the platform cascade families) that
  has the character, else CoreText's cascade for it.
- **CSS family names** (`resolve/mod.rs`) are looked up with fontique's
  `Collection::css_family_id` (see fontique).
- **Fallback instance weight** (`shape/mod.rs`). A font from outside the style's families
  gets the weight of the style's primary face (`Query::matched_weight`), which CoreText
  picks the fallback's instance by (see parley_engine tracking).
- **Platform cascade per script** (`shape/mod.rs`). After the style's own families, the
  family CoreText's cascade list gives the segment's script is tried, as WebKit does on
  macOS (CJK in a serif stack falls back to Songti, in a sans stack to PingFang). Only for
  the script's own characters: a cluster of punctuation, symbols or digits (script Common
  or Inherited, `cluster_is_script_neutral`) skips it and falls back per character, so 」
  after Hangul is PingFang's full-width one, not Apple SD Gothic Neo's narrow one, and ■
  after kana is Lucida Grande's, as in WebKit.
- **Platform fallback per character.** When no font in the stack covers a cluster (for
  example U+2610 BALLOT BOX in the system font), or only a font from fontique's script
  fallback lists does (WebKit has no such lists), CoreText is asked for those exact
  characters, as WebKit's `systemFallbackForCharacters` does. → in Helvetica is Lucida
  Grande (a taller line: 18.72px at 16px), ™ in PingFang SC is Helvetica's (1em wide), and
  Hebrew in Helvetica takes the font WebKit takes. Measured with min- and max-content boxes
  of 14,720 two-character strings in Helvetica (width differences 1,793 → 213, the rest
  being combining marks, see Known gaps) and 330 CJK, kana and Hangul strings with
  punctuation and symbols in Helvetica, Arial and `lang="zh-CN"` (55, 47, 55 → 0).
- **`DEFAULT_FONT_FAMILY`** (`lib.rs`, `resolve/mod.rs`): see blitz-dom, Styles.
- **CJK symbols in the system font** (`shape/mod.rs`, fontique's `Query::ui_font_lacks`).
  The system UI font made for Chinese or Japanese (the element's `lang`, else the user's
  first language) has no glyph for 35 characters: `[ ] · ‚ “ ” „`, ①–⑨ ⓪, ❶–❾ and ➊–➒.
  CoreText's cascade gives them the hidden CJK Symbols Fallback face, at the named instance
  the UI font's weight picks (`QueryFont::instance_weight_for`: Regular, wght 542, or Bold,
  725) and the optical-size axis default, and WebKit draws them so. Only at CSS weights 400
  and 700: those WebKit gets as the UI font itself (regular and emphasized); at any other
  weight the system font is San Francisco at that weight, which keeps them. Measured with
  min- and max-content boxes of 90 strings at every hundred from 100 to 900 and at 350,
  399, 401, 450, 550, 650, 699, 701 and 750 (36–74 width differences per weight → 0), at
  400 with no `lang`, `zh-CN`, `en` and after PingFang SC (72 → 0), and 330 CJK
  punctuation strings (0). WebKit boxes page `system-font-cjk-symbols`.
- **The system font's cascade list** (`shape/mod.rs`, fontique's `Query::ui_list_family`).
  WebKit expands `system-ui` into the UI font followed by CoreText's default cascade list
  for the locale, ahead of the families after it. Script letters take the list's font for
  the script (looked up with the cluster's own letter, `cascade_family`: fontique's samples
  start with rare letters like U+0D00 that Malayalam Sangam MN lacks); punctuation and
  symbols the UI font lacks take the list's font for themselves, even when a named family
  after `system-ui` has them. A face found behind a virtual list entry is shaped without
  the style's variations (`own_variations`): WebKit's virtual font has no axes, so SF
  Bangla stays at its default optical size. Measured against WebKit: Devanagari is Kohinoor
  Devanagari, Gurmukhi Mukta Mahee, Gujarati Kohinoor Gujarati, Odia Noto Sans Oriya, Telugu
  Kohinoor Telugu, Kannada Noto Sans Kannada, Malayalam Malayalam Sangam MN (SF's Indic
  faces before), kana, ✂ and ⓐ Hiragino's interface face (kana 15.72px → 14.78px wide), ❤
  Menlo (closing the ❤️ line-height gap): 17 of 18 scripts and symbols match in width and
  line height (Tamil, see Known gaps).
- **Emoji presentation needs colour glyphs** (`shape/mod.rs`, `QueryFont::has_color_glyphs`).
  A cluster with U+FE0F skips fonts without `sbix`, `COLR`, `CBDT` or `SVG ` tables, as
  WebKit's `ResolvedEmojiPolicy::RequireEmoji` does: "✈️" after the system font is Apple
  Color Emoji's, not San Francisco's outline ✈ (24.0 → 31.5px wide with an `a`).
- **Variation selectors in platform lookups** (`platform_lookup_text`). The text a cluster
  asks the platform about keeps its variation selectors, as WebKit looks for a font that
  renders the whole sequence: "❤︎" skips Menlo (no U+FE0E) for Zapf Dingbats, and sizes the
  line with Menlo, ❤'s own font (`metrics_font`), as for "❤️". 144 emoji and text-selector
  boxes in six stacks and 54 after the system font match. WebKit boxes page
  `system-font-fallbacks`.

- **Hiragino text boxes** (`layout/style_metrics.rs` `BoxMetrics::from_font`). The content
  area reaches down to `FontMetrics::content_descent`, and the half-leading is shared around
  ascent + that descent. At 15px with `line-height: 1.7`, Hiragino text now sits 4.65px down
  its 25.5px line, as in WebKit, not 5.25px.
- **`vertical-align: middle` unrounded** (`layout/style_metrics.rs`). WebKit shifts a `middle`
  box by half its height plus half the parent's x-height, neither rounded. In a quantized
  layout, the `middle` part of a baseline offset (`StyleMetrics::middle_offset`) stays exact
  and only the rest is rounded (`quantized_offset`). The x-height is no longer rounded.
  Measured on the multilingual sample: a 34px image and a 20px span, both `middle`, share
  their top at 46.0. The invoice sample went from 0.175% to 0.028%.
- **Ruby annotations** (`Layout::set_inline_box_annotation`, `layout/line_break.rs`
  `finish_line`). An inline box can carry how far an annotation reaches above it. The line
  grows at the top by whatever the annotation needs beyond the space it may use, floored to
  1/64px. That space is:
  - on the layout's first line, up to the line box's top;
  - on later lines, up to the previous line's content bottom.
  Measured at 15px with `line-height: 1.7`: the first line grows 4.94px, later lines 0.29px.
- **`Layout::distribute_space_around`** (`layout/alignment.rs`). Spreads a one-line layout
  over a width as `ruby-align: space-around`: a share after each word separator and between
  CJK characters, half a share at each end, centred when there are none.
  **`Layout::root_content_extents`** gives the root font's exact ascent and text box descent;
  **`Layout::style_content_extents`** gives the same for the style at an index (blitz-dom's
  fragments of inlines on lines without text).

## parley_web
- **Shaping splits after pending white space** (`collapse.rs`, `builder.rs`).
  `InlineBuilder::push_shaping_split` asked for while collapsible white space is pending
  starts the new segment after the space it collapses to, which belongs to the text before
  (upstream put it before). blitz-dom splits shaping around every text node, as WebKit
  shapes each text node on its own: kerning and ligatures don't reach across elements, so
  in `<span>A</span> long` the A isn't kerned with the space (9.67px, not 8.88px), while in
  `A <span>long</span>` it is (`text-node-shaping` regression page).
- **Inline box edges** (`collapse.rs`, `builder.rs`). `InlineBuilder::push_edge` adds a
  glued inline box for the current span's inline-start or inline-end edge. Edges aren't
  content for white space collapsing: white space at the start of the formatting context
  or after a preserved break is still removed after them, and an edge pushed while white
  space is pending goes after the space it collapses to. Tests in `tests/builder.rs`.

## fontique
- **hvgl fonts are kept** (`scan.rs`). PingFang and other current macOS CJK fonts use
  hvgl outlines. Parley only needs their metrics and shaping tables, and the reader draws
  glyphs through CoreText.
- **CoreText cascade lookup** (`backend/coretext.rs`, `collection/mod.rs`) behind the two
  Parley fallbacks above. A font file the system scan skipped is registered on first use,
  once per collection (`Inner::platform_files`). A set kept per thread instead left later
  collections on that thread without the family, so with one font context per document and
  per rayon thread a mail's fonts (and its table column widths) depended on what was laid
  out before it.
- **`ui-*` generic families** map to `.SF NS`, `.SF NS Mono`, `.New York` and
  `.SF NS Rounded`, as in WebKit.
- **Slanted faces count as italic** (`font.rs`). A face whose `post` table has a non-zero
  italic angle is treated as italic even if it sets neither OS/2 bit. macOS's hidden
  SF Mono italic file is one such face; without this it was picked for upright code.
- **CSS family lookup as WebKit does it** (`collection/mod.rs`, `Collection::css_family_id`):
  registered data families, then system families (not dot-prefixed hidden ones on macOS),
  then a face's PostScript or full name (case-insensitive, variable fonts' named instances
  included, plus `PingFang-SC-Regular`-style names), which selects exactly that face
  (`face_family`, a variable instance pinned at its `wght`), then WebKit's alternate names
  (`webkit_names.rs`: 宋体 and SimSun → Songti SC, 黑体 and 微软雅黑 → PingFang SC,
  微軟正黑體 → PingFang TC, 微軟新細明體 → Songti TC, Arial ↔ Helvetica, Times ↔ Times New
  Roman, Courier ↔ Courier New). Face names are indexed at scan time (`scan.rs`).
- **Localized family names only where CoreText knows them** (`collection/mod.rs`,
  `backend::coretext_family_name`). A name from a font's other-language records is taken
  only if CoreText matches it as a family, as WebKit's font database asks: 宋体-简 is
  Songti SC, but 苹方-简 and 冬青黑体简体中文 aren't PingFang SC or Hiragino Sans GB.
- **CoreText's weights** (`backend::coretext_face_weights`, `Inner::family`). System
  families are matched by the CSS weight CoreText gives each face
  (`CTFontCSSWeightAttribute`, e.g. 400 for PingFang SC Regular, whose OS/2 table says
  500), and the fallback instance is picked by CoreText's weight trait (Lucida Grande's
  regular face is a Regular there, a 500 in CSS).
- **No lookups of hidden faces by name** (`backend::coretext_face_weights`). CoreText can't
  create ".SFNS-Regular" by name: it substitutes Times New Roman and logs a note each time.
- **The weights are cached per font file** (`collection::coretext_face_weights`). Every
  document has its own font context, which loads an installed font's file again as a new
  blob, so the cache is keyed by path and face index (a cache by blob id grew with every mail
  opened: about 13 MB over 1,000 expanded and collapsed messages). Fonts in memory (web fonts,
  the bullet font) are cached by blob, at most 1,024 at a time.
- **The UI font per language** (`backend/coretext.rs`). CoreText's cascade from a system
  UI family starts from the UI font made for the segment's locale
  (`CTFontCreateUIFontForLanguage`), and `Query::ui_font_lacks` says whether that font has
  no glyph for a character (cached per locale), for the CJK symbols above.
- **The UI font's cascade list** (`backend::coretext_ui_list_font`, `Inner::ui_list_family`).
  The first font of `CTFontCopyDefaultCascadeListForLanguages` for the UI font made for the
  locale that maps every character of the text (`CTFontGetGlyphsForCharacters`, which only
  maps what a virtual entry stands in for). Virtual entries (".AppleJapaneseFont",
  ".AppleIndicFont") are resolved to the face they draw with through their graphics font.
  `coretext_cascade` from a UI family tries the list first. Cached per locale and text.
- **Named instance by weight** (`QueryFont::instance_weight_for`). The `wght` coordinate of
  the variable font's named instance whose subfamily name is the CoreText weight nearest a
  CSS weight (Thin 200 … Regular 400 … Bold 700 … Heavy 800). CJKSymbolsFallback.ttc has one
  variable face per region, with instances Thin to Heavy that CoreText lists with those
  weight traits; its OS/2 weight is 542 for all.
- **Synthesis within the `wght` axis** (`font.rs`). The requested weight is clamped to the
  axis before it is compared with the default, so a pinned instance keeps its weight.

## gpui

- **Idle glyph trimming** (`window.rs`, `platform.rs`, `text_system.rs`,
  `gpui_platform_apple/src/metal_atlas.rs`). When the reader evicts old bodies,
  large glyph maps shrink to the current scene. The per-window Metal atlas
  keeps the texture and tile IDs of all three sprite lists, including emoji
  and cached views. Only glyphs can be evicted. Shared atlases opt out.
- **Glyphs where WebKit draws them on macOS** (`text_system/waftmail_glyph_position.rs`,
  `window.rs` `paint_glyph`). Core Graphics, as WebKit uses it, rounds each glyph's horizontal
  position down to one of `n` evenly spaced positions in its device pixel, `n` being
  `ceil(33.33 / size in device pixels)` from 1 to 5: thirds for 12–16px text at 1x, halves
  for 16px text at 2x, whole pixels from 33.4 device pixels. Measured by moving a glyph
  1/64px at a time at 26 sizes from 2 to 64px, at 1x and 2x, in Helvetica, Arial, Georgia,
  Menlo and PingFang SC: the boundaries fall between 8.3 and 8.4, 11.1 and 11.2, 16.6 and
  16.7, and 33.2 and 33.4px. Upstream GPUI rounds to the nearest quarter pixel, so text
  starting at x = 129.66 (a table column) was drawn a third of a pixel right of WebKit's;
  every sample of the comparison set was off by this, 34.63 percent points in total, 12.65
  after. Drawn at the same positions, GPUI's glyphs (which Core Graphics rasterizes) are
  within 3/255 of WebKit's. `SUBPIXEL_VARIANTS_X` is 60 (the least common multiple of 1 to
  5), so a variant is a 60th of a pixel and the platform rasterizers need no change. Whole
  pixels are floored rather than truncated, so a glyph left of 0 keeps its offset. Windows
  and Linux keep upstream's nearest quarter until they are measured against the readers
  there. The package is vendored without its examples.
- **CSS text boxes for the interface** (`text_system/waftmail_css_text.rs`, `taffy.rs`,
  `window.rs`). Off unless the application calls `set_css_text_boxes`. Line heights stay
  exact (19.5px for 13px × 1.5), measured sizes are rounded up to 1/64 of a device pixel,
  and text is painted from its unsnapped origin, as WebKit lays out the current interface.
- **Box and icon edges snapped as WebKit snaps them** (`taffy.rs` `layout_bounds`,
  `window.rs` `snap_bounds`). With CSS text boxes on, every edge is rounded half up to a
  device pixel (`snapRectToDevicePixels`; negative halves go up too) rather than half
  toward zero. A 15px icon centred at x = 663.5 starts at 656 upstream and 657 in WebKit;
  the toolbar of the main window went from 2.87% to 1.61% of its pixels different from
  the WebKit interface. The reader's 81-sample comparison is unchanged (12.52).
- **Drop shadows snapped as WebKit snaps them** (`window.rs` `paint_drop_shadows`,
  `snap_shadow_bounds`). With CSS text boxes on, a shadow's shape is rounded half up per
  edge, not grown to cover every pixel it touches; upstream's cover showed a 0.5px ring on
  all four sides of a menu. GPUI's `blur_radius` is the Gaussian's sigma, half of CSS's
  blur radius, which callers convert.
- **Interface `text-autospace`** (`text_system/waftmail_autospace.rs`, `line_layout.rs`
  `apply_text_autospace`). Off unless the application calls `set_text_autospace`. Between
  an ideograph and a letter or digit, as WebKit spaces "18分钟前", 1/8 of the ideographic
  advance of the font the character after the boundary is drawn in: the advance of "水"
  in that font at the line's size, or the font size when the font has no "水"
  (`TextAutospace::textAutospaceSize`, WebKit's `ic`). So "a文" gets 0.124em at 13–16px
  (PingFang UI's "水" is 0.9922em there; 0.12427 at 11px, 0.12415 at 12px, where its
  optical size makes it wider) and "文a" 0.125em (San Francisco has no "水"). It was 1/8
  of the font size everywhere, 0.010–0.016px too wide per boundary; "18分钟前" at 12px is
  50.4751px, as in WebKit (it was 50.4853).
  - CoreText's own spacing at these boundaries is no longer taken out first: it was
    CoreText's CJK composition, now off (see "No CJK composition" under
    gpui_platform_apple). The earlier patch, `remove_platform_autospace`, measured each
    boundary's extra advance against the character laid out alone and removed up to 0.2em
    of it; it is gone, with the extra layout per boundary it cost.
- **`letter-spacing`** (`style.rs`, `styled.rs` `letter_spacing`, `text_system.rs`,
  `line_layout.rs` `apply_letter_spacing`). `TextStyle`, `TextRun` and `FontRun` carry a
  spacing added after every grapheme cluster, the last one included, as CSS does; runs with
  different spacing are not merged. For the interface's `tracking-[-0.012em]` subject and
  `-0.02em` folder title.

- **Nothing dropped before an ellipsis** (`text_system/line_wrapper.rs`
  `trim_truncation_end`). WebKit's `text-overflow: ellipsis` keeps every character that fits
  in front of the ellipsis, a trailing space or comma included: the command palette's mail
  snippet ends "let you know …" in WebKit. Upstream GPUI drops trailing whitespace and ASCII
  punctuation there ("know…"); its function is kept as `upstream_trim_truncation_end`,
  unused. GPUI's own truncation tests aren't run here (see `scripts/test-vendor.sh`); upstream
  ones that expect the trimming would differ by design.

- **Font smoothing switch** (`text_system/waftmail_css_text.rs`, `window.rs` `paint_glyph`).
  `set_font_smoothing(false)` stops GPUI from thickening glyphs, process-wide.
  `with_font_smoothing(on, f)` overrides it while `f` paints.
  - **Why.** The app's interface CSS sets `-webkit-font-smoothing: antialiased`, so WebKit
    draws interface text unthickened. The reader frame keeps `auto`, so mail bodies stay
    smoothed; the app wraps the body in `widgets::Smoothed`.
  - **Result.** Whole-window difference: dark zh-CN 1.13% → 0.63%, light zh-CN 0.78% →
    0.76%.
  - **Off means off** (`NO_FONT_SMOOTHING`; see "Font smoothing off" under
    gpui_platform_apple). Turned off, a glyph was still rasterized with dilation 0, which
    left Core Graphics' own smoothing on: a bitmap context smooths dark text unless told not
    to. WebKit tells it not to for `antialiased` (`CGContextSetShouldSmoothFonts(false)`).
    `paint_glyph` now passes `NO_FONT_SMOOTHING` (255) as the dilation, which the Apple
    rasterizer reads as "smoothing off". Measured with Core Graphics alone: a 14px San
    Francisco "l" stem covers 1.353 pixels smoothed and 1.192 not (2.702 and 2.380 at 2x);
    13px 1.255 and 1.106. So interface text was a sixth of a pixel bolder than WebKit's at 1x
    and a third of a device pixel at 2x, where it shows on every line. Platforms that don't
    dilate ignore the value.

- **CSS lengths kept exact in layout** (`text_system/waftmail_css_text.rs` `layout_length`,
  `taffy.rs` `AbsoluteLength::to_taffy` and stretched sizes). With CSS text boxes on, every
  length (sizes, padding, margins, gaps, insets) goes to Taffy in 1/64 layout units, as WebKit
  keeps them; painted edges are still snapped half up (above). Upstream rounds each length to a
  whole device pixel first, half toward zero, so the list rows' `py-[1.5px]` was 1px at 1x and
  3 device pixels at 2x: the rows' content sat half a pixel higher than WebKit's at 1x only.
  The list's snapped origin (below) happened to cancel that at 1x and not at 2x.
- **Text boxes as wide as their text** (`elements/text.rs` `TextMeasure`). With CSS text
  boxes on, a text element's measured width is its line's width, rounded up to a 1/64 layout
  unit with every measured size (above), not up to a whole pixel. Upstream's whole pixel moved
  right-aligned text left by up to a pixel ("18分钟前", 48.17px, started at 510 instead of
  WebKit's 510.83 in a list row) and centred text left by up to half a pixel (the list
  avatars' letters). Lines are aligned (`text-align: center`, `right`) within the element's
  unsnapped bounds, as WebKit aligns within the exact width of its box: aligned within the
  snapped width, the empty list's 没有符合筛选条件的邮件 (141.89px in a box snapped to 141) sat
  0.44px left.
- **List items placed from the list's unsnapped origin** (`elements/list.rs` `prepaint`,
  `prepaint_items`; `window.rs` `with_layout_shift`, `layout_bounds`). With CSS text boxes on,
  items are laid out from the list's unsnapped origin, as WebKit places a scroller's children;
  upstream used the snapped origin, so the mail list (at y = 141.625) put everything in it
  0.375px low at 1x and 0.125px high at 2x, which moved the senders' names a device pixel up
  at 2x. The fraction the snapped origin dropped is not added to the element offset, which is
  snapped on its own: `with_layout_shift` adds it to each box's unsnapped place, and the
  box's edges are snapped half up where they land, as WebKit snaps absolute edges. Snapping
  the item's offset and the card's 1.5px inset separately put the focused row's card on
  y = 176 instead of WebKit's 175 (173.625 + 1.5), so the focus ring showed 2px above the card
  and 1px below. Text and SVGs get the unsnapped bounds with the shift. The list's own
  arithmetic (scrolling, autoscroll, hit testing) keeps the snapped bounds.
- **SVG icons at their exact size** (`elements/svg.rs`, `window.rs` `paint_animated_svg`,
  `unsnapped_bounds_of`; `taffy.rs` `unsnapped_size`). WebKit snaps an `<svg>`'s origin to a
  device pixel but scales its view box to the box's exact size; measured by placing a 15,
  15.25 and 14.6px icon at fractional positions at 2x and fitting the drawing (origin +1.0
  device pixel, sizes 30, 30.5 and 29.2 device pixels). Upstream GPUI rasterizes the SVG over
  its snapped bounds, stretching it: the toolbar's 14.5px clock drew 15px wide at 1x. With
  CSS text boxes on, the Svg element keeps its unsnapped bounds from prepaint, the tile is
  rendered at twice the exact size (rounded to a whole tile pixel, a quarter of a device
  pixel at most) and drawn at half its size from the snapped origin.
- **Cropped images mapped onto their pixels exactly** (`window.rs` `paint_image`,
  `exact_sub_tile`; Metal only). When only part of an image is visible (`object-fit: cover`,
  a clipped picture) upstream draws a sub-rectangle of its atlas tile rounded to whole image
  pixels, which moves a magnified image by up to half of one of its pixels: a 6×6 picture
  shown 180×135 with `object-fit: cover` lost its top row. The tile now spans every image pixel
  the visible part samples (bilinear neighbours included), and how far the visible part's edges
  lie inside it, in image pixels, goes to the shader in units of 1/16384 (left and right in the
  sprite's `pad`, top and bottom in the tile's `padding`, which the Metal atlas leaves at 0).
  Other renderers keep upstream's rounding.
- **Interface font features** (`text_system/waftmail_font_features.rs`; `text_system.rs`
  `TextSystem::resolve_font`, `WindowTextSystem::resolve_font`).
  `set_default_font_features(features)` gives every font it resolves these features after its
  own, as `font-feature-settings` on a document's root reaches every element in it.
  - **What WebKit does.** The app's stylesheet (src/styles/index.css, `html, body, #root`) sets
    `"cv02", "cv03", "cv04", "cv11"`. Everything in the document inherits it: Radix's menus and
    dialogs, which are portalled into `body`, and form controls, which Tailwind's preflight
    sets to `inherit`. `tabular-nums` adds `tnum` to it. In San Francisco the four are the open
    "4", another "J", another ":" and another "+". So every time, count and code in the
    interface had a different "4" and ":" from WebKit's. A 13px "4" is 7.79px wide with cv02
    and 8.29px without, so text after a "4" also sat half a pixel further right.
  - **The patch.** The app sets the four in `main` (`widgets::interface_font_features`).
    - The merge happens in `resolve_font`, before the font id cache, so shaping, measuring and
      painting all use one face.
    - A font's own features come first, and a value it sets wins: `("cv02", 0)` turns one off
      for one font.
    - `without_default_font_features(f)` resolves fonts without the defaults while `f` runs on
      that thread. The window's font cache keeps the two answers apart.
  - **Mail.** The reader's frame (SandboxedEmailFrame.tsx) is a document of its own and doesn't
    inherit the features. `widgets::Smoothed` therefore lays out, prepaints and paints the body
    inside `without_default_font_features`; reader-snapshot does the same.
    - Mail's glyphs are chosen by Blitz's own shaping. GPUI only rasterizes the glyph ids it is
      given, and a feature doesn't change how a glyph id is drawn.
    - So the 82 reader samples came out byte-identical at 2x three ways: without the defaults,
      with them, and with them reaching mail.
    - The override still keeps mail's font ids apart from the interface's.
  - **The compose editor.** TipTap injects `.ProseMirror { font-variant-ligatures: none;
    font-feature-settings: "liga" 0 }`, which replaces the inherited four, so the editor has
    the closed "4". crates/rich-text's fonts name the four off (`("cv02", 0)` and so on), so
    the defaults never reach them, wherever the editor shapes text. Without that, the defaults
    took the forwarded mail's body region in the compose suite from 0.76% to 1.16% (1x, on
    screen).
  - **Left as they are.** Preflight resets the features on `code`, `kbd`, `samp` and `pre`.
    - Those are SF Mono in the app, which has none of the four (checked glyph by glyph).
    - The only `kbd` that isn't monospaced is the first-run tour's key cap. Its keys (E, L, R,
      ⌘K, C, ⌘,) contain none of the changed glyphs.
    - The welcome scene (crates/launch-intro) draws with Core Text, as WebKit's canvas draws
      without the document's features.
  - **Tests.**
    - apps/waftmail/tests/interface_font_features.rs checks, through the public API, that a 13px
      "4" is open with the defaults and closed inside the override and with `("cv02", 0)`, that
      the window's cache keeps the two apart, and that `tnum` adds to the defaults.
    - `widgets::tests::interface_font_features_are_the_stylesheets` checks the app's list
      against src/styles/index.css, and that the stylesheet sets features nowhere else.
    - rich-text's `the_interface_features_are_off_in_the_editor` checks that the editor names
      each of the stylesheet's features off.

- **Backdrop filters** (`style.rs` `BackdropFilter`, `Style::paint`; `styled.rs`
  `backdrop_blur`, `backdrop_saturate`, `backdrop_filter`; `window.rs` `paint_backdrop`,
  `end_backdrop_root`; `scene.rs` `Backdrop`, `Scene::backdrops`, `start_backdrop`,
  `end_backdrop`, `end_backdrop_root`, `batch_order`, `split_batch`; `bounds_tree.rs`
  `insert_unshared`). CSS `backdrop-filter: blur(σ) saturate(s)`, which the React interface
  uses for its modal scrims (`backdrop-blur-xs`, 4px), the ⌘K palette's glass (22px,
  165%), the reader's header and the flow view's action bar.
  - **API.** `div().backdrop_blur(px(22.)).backdrop_saturate(1.65)` (or
    `.backdrop_filter(BackdropFilter { blur, saturation })`); `blur` is CSS's length, the
    Gaussian's standard deviation (Tailwind's `backdrop-blur-xs` is `px(4.)`, `-sm` 8, `-md`
    12, `-lg` 16, `-xl` 24), `saturation` 1 for none. Painted as CSS paints it: what is
    beneath the element is blurred and saturated, behind its background, clipped to its
    border box, corner radii and content mask, faded by its opacity.
  - **Order.** `Style::paint` calls `paint_backdrop` in place of painting the drop shadows:
    the scene samples the backdrop there (`start_backdrop`, an order of its own above
    everything its bounds overlap, so it sees everything painted beneath it and nothing
    painted later), then the element's drop shadows, then draws the filtered backdrop back
    (`end_backdrop`, another order of its own) over them, since CSS paints an element's
    shadow above its backdrop. Both are ordered by the element's bounds, which is all a
    backdrop samples (WebKit leaves out what is outside them). `Backdrop` is the first
    `PrimitiveKind`, so primitives sharing its order are drawn after it, and a text layer
    holding a backdrop is split around it as around a native view. Cached views replay it.
  - **Backdrop Root.** After the background the element's content is painted, up to
    `end_backdrop_root` after its border: CSS's Backdrop Root for the backdrop filters
    inside it. As in WebKit, such a filter sees only what the element painted beneath it
    (from its backdrop's drawing back on), over transparency, and is drawn over what is
    beneath it rather than replacing it (`Backdrop::root_order`). The palette's glass sits
    inside its blurred scrim: its backdrop is then only the scrim's 30% black, drawn over the
    page darkened once more, which is what WebKit shows (its centre 234 rather than 243).
  - **Other renderers.** Backdrops aren't primitives: `Scene::backdrops` is a list of its
    own, and `Primitive`, `PrimitiveBatch` and the batches are unchanged, so the crates.io
    renderers for Linux and Windows (wgpu, D3D11), which match on them, build as before and
    draw no backdrop filter (the element's background is drawn, unblurred beneath). Only the
    Metal renderer applies them (see gpui_platform_apple).
- **List items counted at a height hint until drawn** (`elements/list.rs`
  `ListState::reset_with_size_hints`, `ListState::splice_with_size_hints`). A list item not
  drawn yet counts for nothing in the content height, so the mail list's scrollbar thumb was
  as long as if the list ended a little below what was drawn, and scrolling to a row far
  below landed short. React's list is a virtualizer whose rows not drawn count at
  `estimateSize` (26 for a date heading, 84 or 54 for a conversation); these two calls give
  each item such a hint (the existing `Unmeasured { size_hint }`, which upstream only sets
  to one height for all), replaced by the real height once the item is drawn. The first
  layout, and any change of the list's width (as when the scrollbar's gutter appears),
  marks every item unmeasured; upstream drops the heights there, which dropped the hints
  before anything was drawn. A list reset with hints (`StateInner::keeps_hints`) keeps
  them there instead, and each measured item's last height as its hint, as the web
  virtualizer keeps its measurements until it has new ones. Other lists are unchanged.
- **The scrollbar counts the list's padding** (`elements/list.rs` `max_scroll_offset`, behind
  `ListState::max_offset_for_scrollbar`). How far a list scrolls (`scroll`) and a scrollbar
  drag (`set_offset_from_scrollbar`) count its top and bottom padding; the offset reported
  to a scrollbar didn't, so the thumb was drawn for a list shorter by its padding (the mail
  list's thumb 2px longer than WebKit's for the scroller's `py-1.5`) and reached the end of
  its track before the list did.

- **Images drawing pixels they share** (`waftmail_shared_pixels.rs`, `assets.rs`
  `RenderImage::from_shared`, `atlas_bytes`; `window.rs` `paint_image`; `gpui.rs`).
  - **Why.** A mail body's pictures are decoded once by Blitz into RGBA that the body keeps.
    Upstream a `RenderImage` owns BGRA frames, so the reader copied every picture into one:
    each picture was held twice on the CPU, plus the GPU's copy in the sprite atlas.
  - **What.** `SharedPixels::new(width, height, bytes, ChannelOrder, premultiplied)` keeps a
    reference to bytes owned elsewhere (`Arc<dyn AsRef<[u8]>>`, checked to hold
    `width × height` pixels). `RenderImage::from_shared` makes a one-frame image from it.
    When the image is uploaded to the atlas, `atlas_bytes` hands over straight-alpha BGRA
    pixels as they are and converts others (swizzled, unpremultiplied) into a buffer that is
    dropped right after the upload. If the atlas evicts the tile, the next draw converts
    again. `as_bytes` is `None` for a shared image; frames, sizes and `Debug` work as before.
  - **Result.** `--demo thread-images-memory:60` (60 mails with 6 pictures each, from a
    loopback server) keeps a live heap of 36.8 MB while it cycles, against 38.5–40.1 MB
    before. Tests: `waftmail_shared_pixels::tests` (run standalone by `scripts/test-vendor.sh`,
    since GPUI's own suite needs Zed's repository).

- **Menu commands enabled as the application says** (`app.rs` `set_menu_validator`,
  `platform/app_menu.rs`; `window.rs` `focused_text_selection`, `platform.rs`
  `selection_in_update`).
  - **Why.** The shipping app's Edit menu is validated by WebKit: Cut needs text selected in a
    field, Copy text selected anywhere, Paste a field with the focus, Undo and Redo something
    to undo or redo. Upstream GPUI enables a menu item whenever a handler for its action is
    reachable from the focus, which says nothing about a selection; and the focused field's
    selection could only be read through the platform input handler, which takes the app a
    second time and so cannot be called while menu validation holds it.
  - **What.** `App::set_menu_validator(|action, cx| -> Option<bool>)` is asked first when the
    platform validates a menu item; `None` leaves the item to upstream's rule.
    `Window::focused_text_selection(cx)` reads the selection of the focused element that takes
    text input (the handler it registered with `handle_input`) inside an update, `None` when
    the focus is not in such an element.
  - **Result.** The native Edit menu enables its items as WebKit does (the app's
    `src/system/menu.rs`; `tests/system_e2e.rs` `the_edit_menu_is_enabled_as_webkit_enables_it`
    passes on this Mac: nothing selected, a mail body's selection, a compose field with the
    caret and with a selection, the compose body after typing and after ⌘Z).
- **Line breaking as WebKit** (`text_system/waftmail_line_break.rs`, `line_layout.rs`
  `compute_wrap_boundaries`, `line_wrapper.rs`, `style.rs`, `styled.rs`, `elements/text.rs`,
  `text_system.rs` `shape_text_with_options`).
  - **What.** A line wraps where WebKit wraps it. The soft wrap opportunities are WebKit's
    (parley_engine's `webkit_soft_wrap_opportunities`, for the language set with
    `TextSystem::set_language`: UAX #14 as WebKit tailors it, CJK punctuation kept off line
    starts). The line is filled greedily from the glyph positions of the shaped line, so
    kerning, `letter-spacing` and `text-autospace` count. Spaces at the end of a line hang,
    and a line fits when it is at most 1/64px (WebKit's `LayoutUnit::epsilon()`) wider than
    its box. A word too wide for a line overflows unless `overflow-wrap` lets it break
    (`break-word`, `anywhere`, on a line with no earlier opportunity: where
    `TextUtil::breakWord` finds its longest start that fits, else after its first character).
  - **`word-break: break-all`** is WebKit's `InlineContentBreaker`
    (`AtArbitraryPositionWithinWords`), not more soft wrap opportunities: WebKit finds the
    `normal` ones for it, and breaks a word only when it overflows. `midWordBreak` takes the
    word's longest start that fits (as `breakWord` searches for it: an estimate from the
    average character width, then a bisection that starts at twice the room over that
    average, so a start of narrow characters can be missed), then steps back to before a
    character that may start a line (`canBreakBefore`: not punctuation of general category
    Ps, Pe, Pi, Pf or Po other than "\\", not a no-break space, U+2010 or U+2013). It does
    this even when the line has an earlier opportunity; if the word can't be broken there,
    it moves to the next line whole. On an empty line where nothing fits, it breaks after
    its first character, and in a text that isn't 8-bit (anything past Latin-1) after the
    punctuation that follows it too; a word that starts with punctuation breaks before its
    first character that may start a line. Its min-content is its widest character
    (`simplifiedMinimumIntrinsicWidthBreak`). Measured in WebKit: "Q ab" in a box 0.3px wider
    than "Q a" breaks between "a" and "b" for 1,449 of 2,809 pairs of 53 characters and at
    the space for the others, and "ab" alone at 1px for 1,786. The previous version made every
    grapheme boundary an opportunity, which broke before punctuation and filled lines WebKit
    leaves short (12 of the 50 break-all wraps below differed). `TextStyle` carries CSS
    `word-break` and `overflow-wrap` (inherited; `Styled::word_break`, `overflow_wrap`,
    `break_words`, `break_all`), and code that shapes text itself passes them, and
    `white-space: break-spaces`, in a `WrapOptions` to `shape_text_with_options`. They are
    part of the line layout cache's key. Lines whose glyphs aren't in text order (right to
    left) keep upstream's wrapping, now `upstream_compute_wrap_boundaries`.
  - **Why.** Upstream broke after the last space that fit, counting the space, and broke a
    long word anywhere. "La dirección de respuesta de este mensaje antiguo aún no " is
    378.66px with its space and 374.88 without, in a 378px dialog: upstream wrapped before
    "no", WebKit after, and the Spanish reply-address dialog took three lines, not two (5.10%
    of the compose window different, 0.26 after).
  - **Min-content.** Wrapping text measured for `AvailableSpace::MinContent` is as wide as
    its widest unbreakable piece, as in CSS (each grapheme with `overflow-wrap: anywhere`),
    not its whole line.
  - **Ellipsis from the shaped line** (`elements/text.rs` `truncate_end_shaped`). One-line
    `text-overflow: ellipsis` at the end keeps every grapheme whose end, as drawn, leaves
    room for the shaped ellipsis. Upstream summed per-character advances (no kerning,
    spacing or autospace); `LineWrapper::truncate_line` is still used for the start and for
    text of several lines.
  - **Aligned lines without their hanging spaces** (`line.rs` `without_hanging_spaces`). A
    centred or right-aligned wrapped line is placed by its width without the spaces it ends
    with, as WebKit places it; upstream counted the space it wrapped after.
  - **Measured.** `apps/waftmail/tests/text_wrap_webkit.rs`, against `WKWebView` measured
    on the machine the test runs on (`tests/webkit_live`, scripts/ui-snapshot.swift): eight
    texts (English with kerning pairs at 400 and 500, Spanish, Japanese and Chinese with CJK
    punctuation, mixed Chinese and Latin, Traditional Chinese) at every whole width from 40
    to 399px and on each side of every change on macOS 27 to 1/16px, and ten texts with
    `word-break: break-all` (letters, digits, a URL, an address, accented letters) at five
    widths: 3,326 wraps, all the same on macOS 27.0.1. With the trailing space counted and no
    language set, 949 of the first 3,276 differed.
  - **Performance.** Wrapping reads the glyph positions of the shaped line, which the line
    layout cache already keeps; the opportunities are found once per wrapped layout, which
    is cached like the line. Measured with `WindowTextSystem::shape_text_with_options`, cold
    (a new window cache each time, best of 7), 14px: 1,000 list rows of about 18 words
    clamped to two lines at 320px take 0.02–0.06ms more than unwrapped shaping before and
    0.04ms after (en, zh-CN, ja); 30 dialog paragraphs of about 70 words at 380px 0.09–0.21ms
    before, 0.14–0.17ms after, against 0.6–1.6ms of shaping. From the cache, 0.12ms for the
    rows and 0.006ms for the paragraphs, as before.
- **Content language** (`text_system.rs` `TextSystem::set_language`, `platform.rs`
  `PlatformTextSystem::set_language`). The application sets the language of its interface
  text, as `lang` on an HTML page. Line breaking follows it (process-wide), and the platform
  text system makes its system UI font for it (see gpui_platform_apple). Changing it clears
  the resolved fonts and bumps the font generation, so text is laid out again.
- **Caches given back with no window open** (`app.rs` `App::forget_loaded_assets`,
  `text_system.rs` `TextSystem::forget_layout_caches`). The desktop app's page is closed
  when its hidden main window has been away for 120 s, and its memory goes with it. The
  native client closes the window then too (src/system/release.rs), but GPUI keeps every
  loaded asset (`loading_assets`, never trimmed) and the glyph bounds and line wrappers'
  character widths for the life of the application. These two calls drop them; they are
  worked out again when the window is built. The client calls them only when no window of
  its own is left (a compose window keeps them).
- **`transform: scale()` at paint time** (`scene.rs` `PaintScale`, `Scene::paint_scale`;
  `window.rs` `Window::with_paint_scale`, `insert_hitbox`, `paint_path`; `path_builder.rs`
  `Path::scaled`; `elements/scaled.rs` `scaled`). Upstream has no transform for a subtree,
  so React's `scale` animations (ModalDialog's 0.96 → 1, the flow cards' 0.95–0.99) were left
  out. `scaled(s, child)` draws `child` at `s` about a point of its box (its centre unless
  `.origin(x, y)` says otherwise); its layout is untouched. While a scale is active every
  primitive inserted into the scene is moved and sized as it goes in: quads (bounds, corner
  radii, border widths), shadows (bounds, blur, shape), underlines (thickness), glyphs and
  icons (bounds; a sprite's own rotation is conjugated, `S T S⁻¹`), pictures, surfaces,
  native views and backdrop filters (bounds, radii, blur). Paths are scaled in logical
  pixels before they are binned into tiles. Content masks set inside the subtree are scaled
  and stay within the mask outside it, as a clip outside a transformed element isn't
  transformed. Hitboxes inserted inside are stored where they are drawn, so hover and clicks
  find a scaled element where it is on screen while it animates; the element itself keeps
  its unscaled bounds to paint with. Scales nest. Replayed paint ranges (cached views) are
  not scaled again.
  - **Renderers.** The transform is applied on the CPU before batching, so Metal, the
    Windows renderer and wgpu draw it with no shader change. Glyph and icon rasters are
    the ones made for the unscaled size, stretched by the atlas samplers' linear filtering
    (as a browser draws text while a transform animates); they are not re-rasterized.
  - **At rest.** A scale of exactly 1 calls straight through: what is painted is the same,
    byte for byte, as without the wrapper (`test_paint_scale_moves_what_is_painted`).
  - **Tests.** `scene.rs` `paint_scales_move_and_size_about_their_origin` (origin, nesting,
    device pixels, masks, rotations, path curves, quads); `window.rs`
    `test_paint_scale_moves_what_is_painted` (at 1, 1.25, 1.5, 2 and 3x) and
    `test_scaled_elements_are_hit_where_they_are_drawn` (a click beside the drawn box misses,
    one inside it hits; at rest the layout box is hit). GPUI's own unit tests, these among them, run with
    `scripts/test-gpui.sh` (a standalone copy of the crate with the workspace's patched crates
    and lock file, and the fonts and photo some tests read fetched from zed-industries/gpui;
    arguments filter the tests, e.g. `scripts/test-gpui.sh paint_scale scaled_elements`).
- **Files dropped right after typing land** (`window.rs` `dispatch_event`). A file drag from
  the system entering, moving over or released on the window makes the input modality the
  mouse's, as a mouse move does. Upstream left it on the keyboard after a key press, so no
  hitbox counted as hovered and the drop handler under the pointer never ran: a document
  dragged into a compose window after typing in it was lost. Tests: `window.rs`
  `files_dropped_after_typing_reach_the_drop_target`; in the app, the compose end-to-end
  run's `documents` step drops files after the From picker's keystrokes.
- **Tooltips over their element** (`app.rs` `AnyTooltip::source_bounds`, `elements/div.rs`
  `register_tooltip_mouse_handlers`, `handle_tooltip_mouse_move`, `show_tooltip`,
  `window.rs` `prepaint_tooltip`). A div's tooltip carries the bounds its element was last
  laid out with (the hitbox the tooltip's hover check already keeps) and is placed 6px above
  the element, centred on it and kept 4px inside the window, or 6px below where there is no
  room above. Upstream places every tooltip at the pointer, where it covered the button it
  describes. A tooltip on a range of text (`elements/text.rs`) has no bounds of its own and
  stays at the pointer, as does one whose element is scrolled out of sight. Checked in the
  app: `--demo compose:tip`, `compose:tip-discard` and the main window's `--demo tip:<x>,<y>`
  show 保存草稿, 舍弃草稿, 设置 and 收起侧栏 over or under their buttons; the accounts window
  test still closes 关闭添加邮箱's tooltip with Escape. GPUI's own tooltip tests are not run in
  this workspace (see above).

## gpui_platform_apple

- **Core Text descriptor ownership** (`text_system.rs`). Per-family lookups
  use the same Create-rule wrapper as `all_font_names`. The attributes,
  face order and native handle type match zed-font-kit 0.3.0. A regression
  compares the set and order of PostScript names with the original source,
  including Chinese, UI, emoji and missing families.
- **Shaders for older macOS** (`shaders.metal`, `build.rs`). `QuadFragmentInput` and
  `PathTileFragmentInput` carry the prepared background as three flat fields
  (`background_color0`, `background_color1`, `background_tag`) instead of a nested
  `PreparedBackground`; `prepared_background(input)` rebuilds it in the fragment shaders. A
  struct inside a vertex output / `stage_in` struct needs MSL 2.3 (macOS 11), which was the only
  thing keeping the shaders from compiling for 10.13 (MSL 2.0). The values and their flat
  interpolation are unchanged. `build.rs` compiles the shaders for `MACOSX_DEPLOYMENT_TARGET`
  when it is set (packaging, `scripts/package/package.sh`), and for 12.0 as upstream when it
  isn't, so development and test builds compile them as before.
- **Power mode on macOS before 12** (`process_info.rs`). The power-state observer names
  `NSProcessInfoPowerStateDidChangeNotification` by its string instead of linking Foundation's
  constant (macOS 12), and `power_mode` asks `isLowPowerModeEnabled` (macOS 12) only on 12 and
  later. A strong reference to the constant kept the app from launching on macOS 11; the
  selector would raise there.
- **Font smoothing off** (`text_system.rs` `rasterize_glyph`). A glyph asked for with
  dilation `NO_FONT_SMOOTHING` is drawn with `CGContextSetShouldSmoothFonts(false)`, as
  WebKit draws `-webkit-font-smoothing: antialiased` text (see "Font smoothing switch" under
  gpui). Dilation 0 keeps upstream's drawing, which Core Graphics smooths.
- **Glyph bounds at the drawn size** (`text_system.rs` `raster_bounds`). A glyph's bitmap is
  sized from its bounding box in the font made at the size it is drawn at
  (`CTFontGetBoundingRectsForGlyphs` on the copy `rasterize_glyph` draws with), rounded out
  and widened by a pixel on each side as before. font-kit measured it in the font at the size
  it was loaded at; San Francisco's optical size follows the size from 17pt up, so above that
  the outlines drawn weren't the ones measured. Bold "r" starts 146 font units right of its
  origin at 16pt (`opsz` 17) and 95 at 29pt: 0.72px further left at 29px, 1.44 device px on a
  2x display, past the 1px margin, so the 2x h1 of a mail lost the first column of every stem
  ("r", "m", "n", "p", "l", "’"). Windows and Linux measure the glyph run they draw, so they
  have no such gap. Test: `glyph_raster_bounds` (every glyph's bitmap holds all the ink
  CoreText draws for it, regular, bold and italic San Francisco from 12 to 64px at 1x and 2x;
  with the old bounds 220 of its 1536 bitmaps lose ink). The reader samples at 2x: 4.50 →
  4.48 (5 better, none worse); at 1x unchanged; the main window's reader body at 2x 0.02 →
  0.00, its interface text unchanged.
- **Images filtered as Core Graphics filters them** (`shaders.metal`
  `polychrome_sprite_fragment`, `sample_atlas_premultiplied`). A scaled image was sampled from
  the straight-alpha atlas with the hardware's bilinear filter. That mixed in neighbouring
  tiles' texels at a tile's edge: a 1×1 background image tiled at 2x came out half its
  colour. It also interpolated unpremultiplied colours, so a half-transparent green next to a
  transparent pixel got a dark fringe. The fragment shader now reads the four texels itself,
  clamped to the first and last texel centres of the tile (as CG clamps to the image's edge),
  and interpolates them premultiplied. With `exact_sub_tile` (under gpui) it maps the visible
  part of a cropped image onto the tile from the insets it is given. The reader's 81 samples:
  5.96 → 5.42 at 1x, 43.61 → 19.22 at 2x (`corpus-links-and-images` 0.445 → 0.101).
- **Backdrop filters in the Metal renderer** (`metal_renderer.rs`, `shaders.metal`,
  `build.rs`; see "Backdrop filters" under gpui).
  - **Frames without them** are drawn exactly as before, in one pass: the batch loop was
    only moved into `draw_batch`, unchanged. The main window (`scripts/compare-ui.sh`, t01,
    three variants) is pixel for pixel the same with and without this change.
  - **Frames with them** (`draw_primitives_with_backdrops`) are drawn in passes split where
    backdrops are sampled. Each pass draws what is ordered before the next sample, with an
    opaque pre-pass of its own quads and a fresh depth buffer (memoryless on Apple GPUs, so
    it only lives within a pass), loading what the passes before drew; batches are split at
    backdrop orders (`Scene::split_batch`). Between passes each sampled backdrop's pixels
    are copied out of the target and blurred horizontally into a half-float texture; where
    it is drawn back the composite blurs vertically, saturates, and covers the element's
    rounded bounds within its content mask, replacing what is beneath with dual-source
    blending, at the depth of the next quad so that opaque quads painted later still cover
    it. A backdrop within a Backdrop Root samples a transparent texture into which that
    root's primitives, up to the backdrop, are drawn again (`draw_backdrop_root`), and is
    drawn over what is beneath. Textures are pooled from frame to frame.
  - **WebKit's filter, measured** (on-screen captures of `WKWebView`; snapshots leave
    backdrop filters out, so `scripts/webkit-window-capture.swift`). The blur is a Gaussian
    on the colour values as drawn (not linear light: a black and white edge is 122 at the
    edge), and samples only inside the element's border box and the window, weighing what
    it samples up to make up for the rest (rms 0.0015–0.006 fitting that model at element
    and window edges; mirrored, clamped and transparent edges don't fit), so nothing
    outside bleeds in and edges don't darken. Its standard deviation is CSS's times the
    scale factor, less about a quarter of a device pixel (`blur(4px)` fits 3.75 at 1x and
    7.75 at 2x; `blur(22px)` fits as well at 21.75 as at 22), which
    `WEBKIT_BLUR_NARROWING` takes off. Saturation is CSS's `saturate()` matrix on the colour
    values ((55, 114, 182) at 165% becomes (22, 119, 231) in WebKit; the matrix gives 21.6,
    119.0, 231.2). The filter is clipped to the border box's rounded corners.
  - **Wide blurs** (`backdrop_downsampling`): from a standard deviation of six device pixels
    the blur is taken at a half, quarter or eighth of the resolution (where it is still
    three texels or more), averaging blocks down and interpolating back up, as Core
    Animation does; the variance those add is taken off. Against WebKit it is as close as
    the full-resolution blur (scrim mean 0.23–0.31 either way, max 3), and within 3/255 of
    the exact Gaussian (test `wide_backdrop_blurs_are_downsampled_and_still_gaussian`).
  - **Drawables.** A framebuffer-only drawable can't be copied from, so the layer gives
    that up (`setFramebufferOnly(false)`) while frames have backdrop filters, and takes it
    back when they don't; a drawable handed out before the switch is drawn without them
    (`backdrop_work` checks). Offscreen and headless targets are always readable.
  - **Compared with WebKit** (`scripts/compare-backdrop-filter.sh`, 800×600, the page's
    content under GPUI's filters being WebKit's own capture of it, compared in the
    display's colour values): mean and largest channel difference inside the panel 0.15/1
    (1x) and 0.12/1 (2x), in the scrim 0.23–0.31/3 at both, with the panel inside the scrim
    0.04/1 inside it. The panel's edge and corners show up to 25 (30 at 2x) with or without
    the filters: GPUI's rounded-corner antialiasing. For scale: WebKit's filters change the
    scrim by 4–18.5 on average, and before Backdrop Roots the nested panel was 7.3 off.
    ui-compare (more than 40 off) finds no pixel in any region, and 6.7% of the window when
    GPUI leaves the filters out. 2x is WebKit's page zoom on this Mac's 1x display.
  - **Cost** (`examples/backdrop_filter.rs bench`, GPU time of a frame drawn alone, M5 Pro):
    a full-window 4px scrim and a 400×300 22px panel at 800×600 add 0.14 ms at 1x (0.156
    against 0.021) and 0.22 ms at 2x (0.284 against 0.061); the panel inside the scrim
    costs the same. Without downsampling the 2x frame took 1.56 ms.
  - **Tests** (in `scripts/test-vendor.sh`'s copy): what is painted later isn't blurred in,
    uniform colour stays uniform up to the edges, the saturation matrix, the rounded clip
    and everything outside it unchanged, the orders, a backdrop inside a Backdrop Root, and
    wide blurs. `examples/backdrop_filter.rs` (built only in that copy) renders the
    comparison scene and runs the benchmark.
- **Weights between a family's faces** (`text_system.rs` `weighted_variant`). WebKit sets a
  variable font's `wght` axis to the CSS weight, so weight 500 of the system font is wght 500,
  not its Medium face (wght 510) nor, as font-kit's matching picks, Regular. When the matched
  face has a `wght` axis and another value, a variation of it at the clamped weight is made
  with `CTFontDescriptorCreateCopyWithVariation` and registered as a font of its own. Faces
  are keyed by PostScript name plus their `wght` value (`native_font_key`), since a variation
  keeps the PostScript name of its face and upstream mapped it back to the first one
  registered. "收件箱" at 12.5px/500 is 37.208px against WebKit's 37.21 (13px/500: 81.5126
  against 81.5126; 14px/600: 88.707 against 88.707). Vendored to carry this and the change
  below; the rest is upstream's.
- **CJK symbols in the system UI font** (`text_system.rs` `sized_font`, `system_ui_font_at`,
  `font_id`).
  - **What.** A weighted variant of `.SystemUIFont` (any weight its faces aren't at) is made
    at each size as WebKit makes `system-ui` (`UnrealizedCoreTextFont::realize`): a copy of
    the face it came from (`CTFontCreateCopyWithAttributes`) with its variation set to the
    `wght` and to an `opsz` of the font size. Runs shaped with it come back in their own font,
    which `id_for_native_font` registers and draws. 400 and 700 make no variant and don't
    change.
  - **Why.** The UI font made for Chinese or Japanese (the user's first language) has no
    glyph for the 35 characters of "CJK symbols in the system font" under parley, and
    CoreText draws them from the hidden CJK Symbols Fallback face, at that face's instance:
    "·" is 0.48em there. WebKit's font is that UI font only at 400 and 700. At other weights
    the `wght` plus `opsz` variation makes CoreText return San Francisco itself
    (".SFNS-Regular_wdth_opsz110000_GRAD_wght1F40000"), which keeps them ("·" 0.32em at 500).
    Neither a `wght` variation alone (upstream's variant) nor a weight trait does that, and a
    copy of a face already set to a weight goes back to the face's own weight, so the copy is
    made from the face.
  - **Measured.** Against `WKWebView` (`font-family: -apple-system`, no `lang`, `zh-CN` and
    `en`) with zh-Hans first. "··· 展开历史引用" at 11px/500: 84.528 → 79.236px (WebKit 79.236),
    11px/600 84.442 → 79.709 (79.709), 13px/500 99.557 → 92.881 (92.881). "·", "[", "“", "①",
    "···", "a·b", "x" and that string at 11 and 13px, at every hundred from 100 to 900 and at
    350, 399, 401, 450, 550, 650, 699, 701 and 750: 227 of 288 widths differed by more than
    0.01px, now 36, all "“" (since matched: see "No CJK composition"). The same at weights
    400 and 700, bit for bit. "·", "[", "①" and that string at 18 sizes from 10.5 to 32px and
    weights 300 to 800: all match but `[` at 17px/500 and the string from 20px up (at 400 and
    700 too; see Known gaps). Whole window (`scripts/compare-ui.sh`, t01): light zh-CN 0.76%
    → 0.64%, dark zh-CN 0.63 → 0.51, light en 0.82 → 0.70, all from the message list's
    subject "Re: [harborlabs/quayside] …" (list 1.21 → 0.81, 1.03 → 0.62, 1.45 → 1.05; no
    other region changed). Compose window: 9 pixels fewer in the toolbar in every variant.
    Test: `apps/waftmail/tests/system_font_cjk_symbols.rs`.
- **No CJK composition** (`text_system.rs` `layout_line`, `set_composition_language_none`).
  - **What.** The paragraph style every line is laid out with has its composition language
    set to none (`CTParagraphStyleSetCompositionLanguage(style, kCTCompositionLanguageNone)`),
    as WebKit sets it for every line it lays out with CoreText (`getCFStringAttributes` in
    `SimpleFontDataCoreText.cpp`, `paragraphStyleWithCompositionLanguageNone`); its simple
    text path shapes each font's run with `CTFontShapeGlyphs`, which doesn't compose
    either. The setter is SPI (exported by CoreText, declared in WebKit's `CoreTextSPI.h`),
    so it is looked up with `dlsym`; where it is missing nothing changes.
  - **Why.** A paragraph style's composition language is unset by default, and CoreText then
    composes the line for its language, which without `kCTLanguageAttributeName` is the
    user's first language (`zh-CN` set on the line composes the same; `en` doesn't
    compose). For Chinese it swaps full-width punctuation for its half-width forms and
    spaces it itself: "（" alone is 6.72px at 14px against 13.89 (its `hwid` glyph, at x
    −0.363), "）" 6.46, "文（" 25.28 against 27.78 (the ideograph grows by 0.31em, the
    bracket is 0.51em), "，" mid-line 1.006em; it adds 1/8em on each side of "/" or "①"
    between ideographs ("中/英" 35.40 against 31.90; "第①条" 2.75px wider at 11px), up to
    1/8em between an ideograph and a letter or digit (0.04em in "12月"), and 0.085–0.108em
    before "“" and "‘" at every weight (the old "about 0.09em after “" gap). PingFang UI has
    no GPOS table: the spacing is CoreText's own, and the half-width glyphs are the font's
    `hwid` substitutions, which CoreText chooses. The public API has no setting for it; only
    the line's language changes it. GPUI's own `text-autospace` is not involved (it counts
    "/" as other, and the widths above are `AppleTextSystem::layout_line`'s).
  - **Measured.** `AppleTextSystem::layout_line` against `WKWebView` (`font-family:
    -apple-system`, `lang="zh-CN"`, `text-autospace: no-autospace`) with zh-Hans first:
    107 strings (full-width punctuation `，。、：；！？「」『』【】《》〈〉“”‘’…—` alone and in
    context, mixed CJK, Latin and digits, English) at 11, 12, 12.5, 13, 14, 15 and 16px and
    weights 400, 500, 600 and 700: 2,156 of 2,996 widths differed by more than 0.01px, now
    56, all kana (see Known gaps). Through the interface's line layout, with
    `text-autospace: normal` on both sides (and the autospace change under gpui): 2,076
    differed, now the same 56; the interface's whole font list (`-apple-system, …,
    "PingFang SC", …`) gives the same. "“", "“a", "‘", "第①条", "（支持中/英文）",
    "，。、：；！？", "「」『』【】《》〈〉", "他说：“你好。”", "18分钟前" and "Hello, world" at
    10.5–18px and weights 100–900 (14 weights): all match (20 and 24px: see Known gaps).
    Glyph positions in "（支持中/英文）", "A（示例）", "1、2、3" and "「引用」，【通知】" equal
    WebKit's widths of the text before each glyph to the 1/1000px. Latin-only strings
    didn't change. Whole window
    (`scripts/compare-ui.sh`, t01, before and after built from the same tree): light zh-CN
    0.59% → 0.55%, dark zh-CN 0.51 → 0.49, light en 0.66 → 0.61, all in the message list
    (0.81 → 0.65, 0.62 → 0.55, 1.05 → 0.89). Compose window (`scripts/compare-compose.sh`):
    new light zh-CN body 0.19 → 0.00, reply notice 1.04 → 0.31, reply-quote 1.11 → 0.58,
    forward 1.78 → 1.22; English unchanged (the new-message address row differs only by the
    Gmail icon, an SVG that loads asynchronously and is missing from about a third of
    captures with either build). Test: `apps/waftmail/tests/system_font_cjk_punctuation.rs`.
- **The system UI font for the content language** (`text_system.rs` `set_language`,
  `font_for_language`, `load_family`).
  - **What.** Once `set_language` is given a language, each face of `.AppleSystemUIFont` is
    loaded as a copy carrying it (`CTFontCreateCopyWithAttributes` with
    `CTFontDescriptorLanguageAttribute`), the attribute `CTFontCreateUIFontForLanguage` sets
    and through which WebKit makes `-apple-system` for an element's `lang`
    (`SystemFontDatabaseCoreText::createSystemUIFont`). CoreText's cascade from the copy is the
    language's; copies of it (sizes, weights, `system_ui_font_at`) keep it. Fonts resolved
    before are dropped and families load again.
  - **Why.** Without it the UI font is made for the user's first language. For `ja` WebKit
    draws kana and kanji from Hiragino's interface face (`.HiraKakuInterface-W4`, W5 at 500
    and 600, W6 at 700), 0.923em; on a Chinese system GPUI took kanji from PingFang UI
    (0.992em) and kana from the CJK Symbols Fallback face (0.949em): "テスト" was 39.86px at
    14px against WebKit's 38.78 (now 38.78), the Japanese compose toolbar 5.47% different
    (0.46 after) and a Japanese dialog wrapped a line more. For `en`, `fr` and `es` San Francisco
    now draws `[ ] · “ ”` itself, as WebKit does with those `lang`s ("·" 3.448px, not the
    fallback's 5.515 at 11.5px; the reader's English key hint "↑ / ↓ Navigate · E Archive ·
    L Snooze · ⌘K Search" is 6.6px narrower at 12px); `zh-Hant` falls back to PingFang UI
    TC; `zh-CN` is unchanged.
  - **Measured.** `apps/waftmail/tests/system_font_language.rs`: 32 texts in `ja`, `zh-Hant`,
    `en`, `es` and `zh-CN` at 11, 12.5, 13, 14 and 16px and weights 400 to 700 (640 widths)
    against `WKWebView` with each `lang` and the interface's font list for it, measured on the
    machine the test runs on (fallbacks differ between macOS versions): all within 0.01px on
    macOS 27.0.1. `system_font_cjk_punctuation` and `system_font_cjk_symbols` (no language
    set) pass unchanged.
- **Kana in the Japanese UI font whatever the language** (`text_system.rs` `KanaFallback`,
  `kana_ranges`, `kana_fallback`, `layout_line`).
  - **What.** In a run of a system UI face, a kana character (Hiragana, Katakana and their
    extension, halfwidth and supplement blocks) that neither the face nor a font of its cascade
    list before the Japanese UI font has is set in the face CoreText falls back to for Japanese
    (`CTFontCreateForStringWithLanguage` with `ja`: `.HiraKakuInterface-W4`, W5 at 500 and 600,
    W6 at 700). Only when the first font of the cascade list
    (`CTFontCopyDefaultCascadeListForLanguages` for the language) with kana is the Japanese
    one, and not for Japanese, where CoreText falls back to it already.
  - **Why.** WebKit makes `-apple-system` the UI font followed by every font of that cascade
    list (`FontCascadeDescription::effectiveFamilyAt`) and gives a character the first that has
    it. Kana are not in the Chinese fonts listed before the Japanese one, so for `en`, `fr`,
    `es`, `zh-CN` and `zh-Hant` WebKit draws them from Hiragino's interface face (0.923em)
    like `ja`, where a line CoreText lays out falls back to the CJK Symbols Fallback face
    (0.949em): "ー" or "あ" was 13.287px at 14px, WebKit's 12.927. A Japanese subject in an
    English or Chinese interface was wider than WebKit's, and 9 break-all wraps of
    `text_wrap_webkit` differed (".ー", "’あ", "·ー" at the width where WebKit breaks after
    the punctuation).
  - **Measured.** The fonts WebKit picks were read from the probe page of `text_wrap_webkit`'s
    cases in `WKWebView` (`lang="en"`, the interface's font list): "ー" and "あ" 12.927px,
    "中" 13.891 (PingFang UI SC, unchanged), "Q ." 18.443. With it all 8,944 wraps of
    `text_wrap_webkit` match WebKit 625.1.29, and `system_font_language`,
    `system_font_cjk_punctuation` and `system_font_cjk_symbols` pass.
- **CJK characters in the cascade font** (`text_system.rs` `CjkFallback`, `cjk_ranges`,
  `cjk_fallback`, `line_face`, `layout_line`).
  - **What.** In a run of a system UI face, a character of the CJK blocks (ideographs, CJK
    punctuation, fullwidth forms; `is_cjk_block`) the face lacks is set in the first font of
    the face's cascade list for the language that has it, when CoreText would lay it out in
    another face than that font does. Checked per character and cached per face and size.
  - **Why.** As for kana above, WebKit falls back through the cascade list: for Chinese the
    virtual Chinese UI font (".AppleSimplifiedChineseFont"), which draws from PingFang's
    interface Text face at every size. A line CoreText lays out falls back to the same face
    up to 19pt but to PingFang's Display face from 20pt, whose ideographs are 0.940em before
    tracking against the Text face's 0.973em. Measured (semibold "您", advance per em):
    WebKit 0.991 at 19 and 20, 0.988 at 21, 0.985 at 22–28, 0.979 at 40; CoreText 0.991 at
    19, then 0.958, 0.955, 0.952, 0.946. The flow card's 20px subject ("Re: Q1 发布计划和评审时间",
    −0.022em) was 3.5px shorter than WebKit's, and the Latin after CJK shifted with it. Below
    20pt nothing changes, since both pick the same face.
  - **Tests.** `apps/waftmail/tests/system_font_cjk_display_sizes.rs` measures CJK texts in
    `zh-CN`, `zh-Hant`, `en` and `ja` at 13–40px in `WKWebView` on the machine and compares.

## gpui_platform_windows and gpui_renderer_wgpu
Vendored so the Windows backend and the Linux renderer and text system build against the
patched gpui above, and for the input method's keys below; nothing they draw is changed.
- **`FontRun::letter_spacing`** (`gpui_platform_windows/src/direct_write.rs`,
  `gpui_renderer_wgpu/src/cosmic_text_system.rs` `clip_font_runs`). The crates.io sources
  build `FontRun` without the field gpui's `letter-spacing` patch added, which fails to
  compile; they now pass the run's spacing on, which gpui's line layout applies after shaping
  on every platform. Checked by building both on GitHub's Windows and Linux runners
  (`.github/workflows/native.yml`); the `FontRun`s built in gpui_renderer_wgpu's own tests are
  not patched, as those tests are not built here.

- **Keys belong to the input method while it composes** (`gpui_platform_windows/src/events.rs`,
  `platform.rs`, `window.rs`, marked `WaftMail:`; #142). The message loop shows a key press to
  the application before `TranslateMessage`, and one the application takes never gets there.
  Between `WM_IME_STARTCOMPOSITION` and `WM_IME_ENDCOMPOSITION` (or the window losing the
  keyboard) keys now go straight to `TranslateMessage`, whether the input method marks them
  `VK_PROCESSKEY` or sends them on as they are; a `VK_PROCESSKEY` is never a key of the
  application's. And a word committed with no composition string left to read no longer hands
  its message to `DefWindowProc` too, which would type the word a second time. Reported with
  WeType 3.0.4 on Windows 10, which is not on the CI runner: tests/ime_e2e.rs posts the
  messages of a composition instead.

## gpui_platform_linux
- **X11 windows where the application puts them** (`src/linux/x11/window.rs`, marked
  `WAFTMAIL:`). The crates.io source sets no USPosition/USSize in `WM_NORMAL_HINTS`, so a
  window manager such as Openbox (the Linux CI runner's) places a new window itself, and the
  main window's place restored from the last run (apps/waftmail src/system/window.rs) was
  lost. The hints now say the place and size are the application's. The window was also
  created 2px right of the place asked for (a workaround for a window at the server's default
  0,0, which is still applied to that case), which moved a kept place 2px further each run;
  it is now created at the place asked for. Type-checked with scripts/check-cross.sh; run on
  the Linux CI runner only.

## Known gaps
- **Backdrop filters.**
  - Only the Metal renderer draws them; on Linux and Windows the element is drawn without
    its backdrop blurred.
  - Backdrop Roots come only from backdrop filters. CSS also makes one of an element with
    opacity below 1, a filter, a mask or a blend mode, which GPUI doesn't paint as groups;
    and an element whose filter has no effect (`blur(0)`) isn't one here. A backdrop's root
    content is what is ordered after the root's backdrop, so content painted earlier
    outside the root's bounds but overlapping the inner backdrop would be included.
  - The 2x comparison used WebKit's page zoom on a 1x display; on a Retina display Core
    Animation's blur wasn't measured. In a transparent window the filtered backdrop
    replaces what is beneath, which WebKit may composite differently.
  - WebKit filters in the display's colour space, GPUI windows draw sRGB values the system
    then converts, so on screen the blur mixes slightly different values (a few levels on
    saturated colours).
- **Interface text (GPUI on CoreText).**
  - At exactly 17px CoreText keeps the UI font at every weight, so WebKit too draws the CJK
    symbols from the fallback face, at the instance of the face its weight maps to (Medium
    for 450–549). GPUI's variant comes from the face font-kit matches (Regular for 500), so
    `[` at 17px/500 is 5.649px against 5.783. The interface has no 17px text.
  - CJK text is narrower than WebKit's from 20px up, at every weight, by about 0.034em per
    PingFang glyph: "··· 展开历史引用" by 4.02px at 20px (4.8 at 24px), "，。、：；！？" by
    4.70 (5.60), "第①条" by 1.34 (1.60). Sizes up to 18px match.
  - The interface's `font-feature-settings: "cv02", "cv03", "cv04", "cv11"` (index.css) isn't
    set on native text. In San Francisco they make "4" 0.53px narrower at 14px ("0123456789"
    82.70px in WebKit, 83.23 without them), which can move a wrap in text with digits.
- A caption's `min-width` and `max-width` apply to its `auto` width only as lengths and
  percentages of the table's width; a caption in a right-to-left table puts an
  over-constrained width at its left margin, where CSS ignores the right margin in LTR only.
- Arabic letters split by elements keep their joining forms across the split (Parley's
  shaping splits keep them); whether WebKit joins them there isn't measured.
- `vertical-align: middle` puts an atomic inline about 0.1–0.2px from where WebKit does
  (an inline-block cell in an anonymous cell: 2.00 against 2.11px; not re-measured since
  `middle` shifts became unrounded).
- **Ruby.**
  - A base narrower than its annotation is centred, not spread between its characters.
    WebKit spreads `漢字` under a ten-character reading 22.5px apart.
  - Annotations overhang at the ends of wrapped lines, which WebKit doesn't do.
  - `ruby-position: under`, `<rtc>` and ruby in vertical text aren't laid out.
- **WebKit's extra overflow below nested block-in-inline content.** When an inline inside
  another inline wraps a block, with a margin just above that block and nothing inline before
  it, WebKit's scroll height runs that margin past the block's bottom once more for each level
  of inline nesting: `<span><div style="margin-bottom:30px">a</div><font><div>b</div></font></span>`
  makes a frame 28px taller than its content in WebKit (with the reader's 2px body padding),
  `<font><b>` 58px. Only blank space at the end of such a mail; `<span><p>a</p><font><p>b</p></font></span>`
  and blocks directly in one inline match. Seen in two random corpus samples (-33, -27).
- **Marquee doesn't scroll.** WebKit animates `<marquee>` text; the native reader lays it out
  where WebKit does but draws the text still, at its start.
- CSS lengths that Taffy lays out (`height`, `width`, percentages of a containing block)
  aren't rounded down to WebKit's 1/64px layout units: 50 blocks `height: 19.0078px` stack
  to 950.39px natively, 950px in WebKit. Widths of shrink-to-fit inline-blocks likewise,
  so positions along a row of them drift by about 0.1px. Inline content (above) is rounded.
- Lines are stacked in f64 and the total height passed on as f32, where WebKit adds f32
  line heights: 50 lines of `line-height: 17.99px` are 899.5px natively, 899.484375px in
  WebKit.
- A run of empty inlines in a block other than the list item, ahead of the block that takes
  its marker (`<li><div><span></span><p></p></div>`), isn't given the line WebKit's
  anonymous block gets: the search only follows the item's own anonymous blocks.
- A `display: contents` element's span box adds its font's line height to the lines its
  inline descendants are on, which CSS doesn't (it has no box). Only matters when its own
  font is larger than its content's.
- Elliptical corners on images and on boxes clipping their content (`border-radius: 50%`
  on a non-square image): GPUI's corners are circular, so they take the smaller radius and
  a 160×90 image is drawn as a pill, not an ellipse. Content other than solid backgrounds
  and images (text, paths) isn't cut at a rounded clip's corners.
- Tamil Sangam MN, whose line gap is negative (-0.103em): WebKit's `line-height: normal`
  line is 17.64px at 16px (13.22 at 12px, 22.05 at 20px), native 18px; after the system
  font 20.61px versus 20.80px. Not modelled yet.
- A combining mark the base character's font lacks (`(́`, `￥́`, ZWJ after CJK): WebKit keeps
  the base in its font and gives the mark its own advance; native moves the whole cluster
  to a font that has both, so the base is narrower or wider.
- Kana pairs with kerning in Hiragino (`ッア`, `ーア`) are 1.3–1.6px narrower natively.
- WebKit caches a fallback font per primary font and character, so in a document whose
  first use of, say, Arial with CJK is at weight 300, later 400 text keeps the tracked
  fallback. That order dependence isn't modelled; text at a face's own weight (400, bold)
  matches.
- A face found by its PostScript or full name and asked for a heavier weight
  (`font-family: ArialMT; font-weight: 700`) gets synthetic bold in WebKit, whose CJK
  fallback is then untracked; native tracks it.
- The system UI font is up to 0.005px per glyph off at some sizes between its `trak` sizes
  (20.5px, 25px, 27px; none at 14, 14.25, 33, 34, 40, 48 or 70px). It isn't a whole
  tracking unit, so it likely comes from the optical-size axis, not from tracking.
- Lantinghei SC's three faces all have CSS weight 400 in CoreText; WebKit takes the first
  one CoreText lists (Extralight), native a heavier one.
- Negative inline margins are laid out as negative edge widths, which Parley handles but
  WebKit-compared fixtures don't cover yet. `background-image` on inline boxes isn't
  painted (only `background-color`).
- Fixed table layout (`table-layout: fixed`) is Blitz's own implementation, not a port
  of WebKit's.
- In the collapsing border model, RTL tables are laid out left to right, and inset and
  outset borders are painted solid.
- `text-transform: capitalize` treats the start of a padded inline as a word start.
- The content area of an inline box uses the font's exact ascent and descent, which WebKit
  rounds to whole pixels, so an inline reaching past the end of the mail can leave its frame
  a pixel shorter, and an inline background can be a fraction of a pixel off.
- The trailing part of an inline split around blocks (`<i>text<div>…</div></i>` at the end
  of a mail) adds to WebKit's `scrollHeight` in ways not yet reproduced: one generated
  sample (corpus-random-10) is 33px shorter natively, with every element box matching.
- In a table whose height is set, a cell's percentage height makes WebKit give the table's
  extra height to that row first; native shares it among the rows without a fixed height.

## Responsive pictures in narrow mail columns

- `taffy/src/compute/block.rs` applies the replaced element's min-content width cap even
  when the element already has a preferred width. A block image with `width="450"` and
  `max-width:100%` in an auto-sized table can therefore fit a 375px cell. Previously the
  cell insisted on 450px and the reader shrank the entire mail to 83% of its original size.
- `blitz-dom/src/layout/replaced.rs` clamps two explicit dimensions independently, as
  WebKit does. An image with an automatic height still follows its intrinsic ratio.
  `crates/mail-html/tests/wide_mail.rs` covers the two sizing modes, a minimum width
  and resizing a column back and forth.
- On macOS 27 arm64 at 1x, a 375px light reader comparison against WebKit with the
  desktop reader's fit calculation reduced the order confirmation sample's pixel
  difference from 18.385% to 0.051% and the rich signature's from 19.222% to 0.293%.
  Both frame heights now match. The 28 samples at 521px and 85 samples at 716px
  had unchanged difference percentages. Mail that still requires zoom can differ in
  text layout because WebKit scales the CSS before laying out the text.

## Fitting wide macOS mail at the display density

The macOS reader applies CSS zoom to the root before layout, using the integer
scroll width. Text, borders and automatic table sizing all see the fitted size.
In `blitz-dom/src/text/parley/stylo_to_parley.rs`, fonts starting at 9px or more
keep a 9px minimum while fitting. Smaller text, including zero-sized preheaders,
scales normally. The corresponding adjustment in `stylo_taffy/src/wrapper.rs`
handles margins computed as one em. At this stage Stylo has resolved the units,
so an explicit margin equal to the font size is treated the same way.

`blitz-dom/src/document.rs` updates Stylo's pixel ratio when display density
changes. `blitz-dom/src/stylo/presentational_hints.rs` represents a legacy table
frame as a 1px CSS length so it zooms with the other borders.

The `wide_mail` tests cover font sizes, repeated layout, link and selection
coordinates, fractional scroll width and a change of display density. With the
frames exported and snapshot binaries built in `native`, repeat the macOS check
for each theme, width and density with a distinct output directory.

```sh
WAFT_LANE=test WAFT_COMPARE_OUT=target/light-375-2x scripts/compare-2x.sh light fixture --width 375 --scale 2
```

On macOS arm64, 28 synthetic messages at 375px and 521px, light and dark, 1x
and 2x, gave 224 matching heights and 223 pixel differences below 1%. The dark
521px 1x case for fixture 04 measured 1.020%. The table frame and scroll width
corrections reduced six differences at 2x and left the other 218 unchanged.

## SVG background edges, inline shadows and overlapping table rows

In `blitz-paint/src/render/background.rs` and `render.rs`, the SVG background's
existing isolation layer clips to its positioned CSS image viewport. This keeps
shapes inside the image even on a taller table cell. The surrounding CSS box
still applies its own clip. The image's viewBox mapping stays inside that
viewport, and ordinary image elements keep their existing clip.

`render/inline_box.rs` draws shadows on inline fragments, including transparent
spans. `render/box_shadow.rs` paints a spread-only outer shadow that needs its
centre cut out as one even-odd ring. An in-flow block extending above its cell
can overlap a preceding row. In that case `render.rs` paints block backgrounds
before inline content in the table subtree. Positioned elements and composited
groups stay intact, and ordinary tables retain a single pass.

The `inline_backgrounds` mail-html tests inspect the recorded clip, shadow
centre and command order, including positioned and translucent overlaps.

## Releasing reader resources and restoring the X11 client origin

- GPUI's existing layout-cache reset also calls a default no-op platform hook. Core Text
  discards sized fonts, kana/CJK fallbacks and tab styles, keeping stable font identifiers.
  Each size-dependent map is bounded even while the window remains visible.
- The Metal renderer retires the sheet's backdrop pool on the first plain frame. The
  headless regression draws a blurred, a plain and a blurred frame on the same renderer.
- X11 supplies StaticGravity alongside the existing position and size hints. The saved
  origin refers to the client in root coordinates. Run 49288665433 showed Openbox adding
  (1, 22) on each launch. With gravity alone, a later real ConfigureNotify could replace
  the requested (100, 200) with the client's (1, 22) inside its decoration frame.
  `src/linux/x11/client.rs` passes the full event to `window.rs`. Synthetic notifications
  supply root coordinates directly. For real notifications, TranslateCoordinates maps
  the client origin to the root, queued alongside GetGeometry. A failed translation
  retains the last valid origin. A move and resize in one event update both values.
  The blocking regression is `the_window_opens_where_it_was_on_a_screen_that_is_there`
  in the native system tests, running under Openbox on Linux.

## Deterministic scaled bounds

On arm64 the release build failed the upstream seeded bounds-tree test at item 529.
An earlier rectangle combined a negative NaN origin and positive NaN extent. The
calculated right edge could compare above or below every real point depending on
which NaN payload an addition propagated. ScaledPixels addition now gives NaN sums
a fixed bit pattern so that the packed index and direct intersection agree. Signed
zero and finite coordinates keep their ordinary arithmetic. Run scripts/test-gpui.sh
to check the original oracle and the small mixed-NaN regression. On macOS this
also runs the Apple platform suite with the font assets used by the GPUI suite.
