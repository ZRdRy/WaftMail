// Copyright 2024 the Parley Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::BreakReason;
use alloc::vec::Vec;
use super::spacing::{EffectiveSpacing, Justification, is_word_separator, push_cluster_gaps};
use super::whitespace::preserved_tab_advance;
use crate::data::LayoutData;
use crate::style::Brush;

/// Alignment of a layout.
#[derive(Copy, Clone, Default, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Alignment {
    /// This is [`Alignment::Left`] for LTR text and [`Alignment::Right`] for RTL text.
    #[default]
    Start,
    /// This is [`Alignment::Right`] for LTR text and [`Alignment::Left`] for RTL text.
    End,
    /// Align content to the left edge.
    ///
    /// For alignment that should be aware of text direction, use [`Alignment::Start`] or
    /// [`Alignment::End`] instead.
    Left,
    /// Align each line centered within the container.
    Center,
    /// Align content to the right edge.
    ///
    /// For alignment that should be aware of text direction, use [`Alignment::Start`] or
    /// [`Alignment::End`] instead.
    Right,
    /// Justify each line by spacing out content.
    ///
    /// The last line of a paragraph is start-aligned instead, unless
    /// [`AlignmentOptions::last_line_alignment`] is set.
    Justify,
}

/// Additional options to fine tune alignment
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AlignmentOptions {
    /// If set to `true`, "end" and "center" alignment will apply even if the line contents are
    /// wider than the alignment width. If it is set to `false`, all overflowing lines will be
    /// [`Alignment::Start`] aligned.
    pub align_when_overflowing: bool,
    /// The alignment of the last line of each paragraph: the last line of the layout and every
    /// line that ends in an explicit line break. This corresponds to the CSS `text-align-last`
    /// property.
    ///
    /// If set to `None`, those lines use the alignment passed to [`Layout::set_alignment`], except that
    ///  [`Alignment::Justify`] falls back to [`Alignment::Start`]. This is the behavior of
    /// `text-align-last: auto`.
    ///
    /// [`Layout::set_alignment`]: crate::Layout::set_alignment
    pub last_line_alignment: Option<Alignment>,
}

#[expect(
    clippy::derivable_impls,
    reason = "Make default values explicit rather than relying on the implicit default value of bool"
)]
impl Default for AlignmentOptions {
    fn default() -> Self {
        Self {
            align_when_overflowing: false,
            last_line_alignment: None,
        }
    }
}

/// Align the layout. This applies to the full layout at a time, because the alignment implicitly
///  uses the widest width in the layout if no max advance was provided.
///
/// TODO: Evaluate whether aligning a line at a time might be faster (better cache locality?).
pub(crate) fn align<B: Brush>(layout: &mut LayoutData<B>) {
    let alignment = layout.alignment_setting;
    let options = layout.alignment_options;
    layout.alignment = Some(alignment);

    let is_rtl = layout.base_level.is_rtl();

    // Apply alignment to line items
    for line in &mut layout.lines {
        line.justification.amount_per_opportunity = 0.;

        let indent = line.metrics.indent;

        if is_rtl {
            // In RTL text, trailing whitespace is on the left. As we hang that whitespace, offset
            // the line to the left. Note: indent is not subtracted here because `free_space` below
            // already accounts for it.
            line.metrics.offset = -line.metrics.hanging_advance;
        } else {
            line.metrics.offset = indent;
        }

        // Compute free space.
        let line_width = line.metrics.inline_max_coord - line.metrics.inline_min_coord;
        let free_space = line_width - indent - line.metrics.advance + line.metrics.hanging_advance;

        if !options.align_when_overflowing && free_space <= 0.0 {
            if is_rtl {
                // In RTL text, right-align on overflow.
                line.metrics.offset += free_space;
            }
            continue;
        }

        let is_last_line = matches!(line.break_reason, BreakReason::None | BreakReason::Explicit);
        let line_alignment = if !is_last_line {
            alignment
        } else if let Some(last_line_alignment) = options.last_line_alignment {
            last_line_alignment
        } else if alignment == Alignment::Justify {
            Alignment::Start
        } else {
            alignment
        };

        match (line_alignment, is_rtl) {
            (Alignment::Left, _) | (Alignment::Start, false) | (Alignment::End, true) => {
                // Do nothing
            }
            (Alignment::Right, _) | (Alignment::Start, true) | (Alignment::End, false) => {
                line.metrics.offset += free_space;
            }
            (Alignment::Center, _) => {
                line.metrics.offset += free_space * 0.5;
            }
            (Alignment::Justify, _) => {
                // Justified alignment doesn't apply if the line overflows or if there are no
                // whitespace gaps to adjust. In that case, start-align, i.e., left-align for LTR
                // text and right-align for RTL text.
                if free_space <= 0.0 || line.num_justification_opportunities == 0 {
                    if is_rtl {
                        line.metrics.offset += free_space;
                    }
                    continue;
                }

                line.justification.amount_per_opportunity =
                    free_space / line.num_justification_opportunities as f32;
            }
        }
    }

    let mut cluster_gaps = core::mem::take(&mut layout.cluster_gaps);
    cluster_gaps.clear();
    for line in &layout.lines {
        if !line.has_spacing && !line.has_tabs && line.justification.amount_per_opportunity == 0.
        {
            continue;
        }
        // WAFTMAIL: the advance from the line's start, for the tab stops.
        let mut x = 0.;
        for item_idx in line.item_range {
            let item = &layout.line_items[item_idx];
            let spacing =
                EffectiveSpacing::new(layout.runs[item.index].spacing, line.justification);
            let gaps_start = (!spacing.is_zero() || line.has_tabs).then(|| {
                let gaps_start = cluster_gaps.len();
                let slice = item.slice(layout);
                push_cluster_gaps(
                    &mut cluster_gaps,
                    slice,
                    spacing,
                    item.is_rtl(),
                    item.split_off_by_l1,
                );
                // WAFTMAIL: a preserved tab reaches its tab stop, as when the line was broken
                // (`preserved_tab_advance`); the extra advance is a gap after it.
                if line.has_tabs {
                    let gaps = &mut cluster_gaps[gaps_start..];
                    for (cluster, gap) in slice.shaped_clusters().iter().zip(gaps) {
                        let style = &layout.styles[cluster.style_index as usize];
                        if let Some(tab) =
                            preserved_tab_advance(cluster.whitespace(), style, cluster.advance, x)
                        {
                            gap.after += tab - cluster.advance;
                        }
                        x += cluster.advance + gap.total();
                    }
                }
                gaps_start as u32
            });
            layout.line_items[item_idx].gaps_start = gaps_start;
        }
    }
    layout.cluster_gaps = cluster_gaps;
}

/// WAFTMAIL: whether WebKit spreads ruby content around `c`, as an ideograph or other
/// full-width CJK character (`FontCascade::isCJKIdeographOrSymbol`, roughly).
fn is_cjk_expansion_char(c: char) -> bool {
    matches!(c as u32,
        0x1100..=0x11FF   // Hangul Jamo
        | 0x2E80..=0x2FDF // CJK radicals, Kangxi radicals
        | 0x3000..=0x303F // CJK symbols and punctuation
        | 0x3040..=0x30FF // Hiragana, Katakana
        | 0x3100..=0x31BF // Bopomofo, Hangul compatibility Jamo, Kanbun
        | 0x31F0..=0x31FF // Katakana phonetic extensions
        | 0x3200..=0x4DBF // Enclosed CJK, compatibility, extension A
        | 0x4E00..=0x9FFF // CJK unified ideographs
        | 0xAC00..=0xD7AF // Hangul syllables
        | 0xF900..=0xFAFF // CJK compatibility ideographs
        | 0xFE30..=0xFE4F // CJK compatibility forms
        | 0xFF00..=0xFFEF // Half-width and full-width forms
        | 0x20000..=0x3FFFF)
}

/// WAFTMAIL: CSS `ruby-align: space-around` for a single-line layout (a ruby base or annotation)
/// that is to fill `width`, in layout units: the free space is shared between the expansion
/// opportunities (after each word separator, and between CJK characters), with half a share
/// at each end, as WebKit spreads ruby content. Without opportunities the content is centred.
/// Does nothing for layouts of more than one line, or no free space.
pub(crate) fn distribute_space_around<B: Brush>(layout: &mut LayoutData<B>, width: f32) {
    if layout.lines.len() != 1 {
        return;
    }
    let line = &layout.lines[0];
    let content = line.metrics.advance - line.metrics.hanging_advance;
    let free = width - content;
    if free <= 0. {
        return;
    }
    // The atoms after which there is an opportunity: (item, cluster offset in the item)
    let mut opportunities: Vec<(usize, usize)> = Vec::new();
    let mut atoms = 0usize;
    let mut last_atom: Option<(usize, usize)> = None;
    for item_idx in line.item_range {
        let item = &layout.line_items[item_idx];
        let slice = item.slice(layout);
        let base = slice.shaped_clusters_range().start;
        for atom in slice.atoms_start() {
            atoms += 1;
            let clusters = atom.shaped_clusters();
            let last = (atom.shaped_clusters_range().start - base) as usize + clusters.len() - 1;
            let first_char = atom.characters().first().and_then(|c| {
                layout.text.get(c.text_byte_range()).and_then(|t| t.chars().next())
            });
            let is_opportunity = is_word_separator(clusters[0].whitespace())
                || first_char.is_some_and(is_cjk_expansion_char);
            if is_opportunity {
                opportunities.push((item_idx, last));
            }
            last_atom = Some((item_idx, last));
        }
    }
    // No opportunity after the last atom: the end gets half a share instead
    if opportunities.last() == last_atom.as_ref() {
        opportunities.pop();
    }
    if atoms == 0 || opportunities.is_empty() {
        layout.lines[0].metrics.offset += free * 0.5;
        return;
    }
    let share = free / (opportunities.len() + 1) as f32;
    let line = &layout.lines[0];
    let mut cluster_gaps = core::mem::take(&mut layout.cluster_gaps);
    cluster_gaps.clear();
    let mut starts = Vec::new();
    for item_idx in line.item_range {
        let item = &layout.line_items[item_idx];
        let start = cluster_gaps.len();
        push_cluster_gaps(
            &mut cluster_gaps,
            item.slice(layout),
            EffectiveSpacing::new(layout.runs[item.index].spacing, Justification::NONE),
            item.is_rtl(),
            item.split_off_by_l1,
        );
        for &(_, cluster) in opportunities.iter().filter(|(i, _)| *i == item_idx) {
            cluster_gaps[start + cluster].after += share;
        }
        starts.push((item_idx, start as u32));
    }
    for (item_idx, start) in starts {
        layout.line_items[item_idx].gaps_start = Some(start);
    }
    layout.cluster_gaps = cluster_gaps;
    layout.lines[0].metrics.offset += share * 0.5;
}
