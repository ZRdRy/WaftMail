//! WAFTMAIL: `<ruby>` laid out as WebKit lays it out (`ruby-position: over`,
//! `ruby-align: space-around`), measured on macOS 27 with range rects:
//!
//! * The `<ruby>` is an atomic inline here. Its base text (everything but the `<rt>`s and the
//!   hidden `<rp>`s) is its own line; each `<rt>` annotates the base before it, back to the
//!   previous `<rt>`.
//! * Each pair spans the wider of its base and annotation. Both are spread over that width
//!   `space-around` (shares after word separators and between CJK characters, half a share at
//!   each end; centred without any), so `漢字` with `かんじ` puts the kana 2.5px apart.
//! * An annotation wider than its base may overhang the neighbouring content by up to half the
//!   annotation's font size on each side, but not another ruby and not the edge of the block.
//!   (WebKit doesn't overhang at the edges of wrapped lines either; that isn't known here, as
//!   the ruby is laid out before the line it sits on.)
//! * The annotation box is as tall as its fonts' content area (line height ignored), and sits
//!   directly on the top of the base's content. The line the ruby is on grows for it (see
//!   `parley::Layout::set_inline_box_annotation`).
//!
//! Known gap: a base narrower than its annotation is centred, not spread between its characters
//! (WebKit spreads `漢字` under a 10-character reading 22.5px apart).

use blitz_traits::node_id::NodeId;
use parley::IndentOptions;
use parley::layout::PositionedLayoutItem;
use style::values::specified::box_::DisplayInside;

use crate::NodeData;
use crate::layout::LayoutPassState;
use crate::node::TextBrush;

/// One base and its annotation.
pub(crate) struct RubyPair {
    /// The `<rt>`.
    rt: NodeId,
    /// Its inline box's index in the ruby's layout.
    box_index: usize,
    /// Width of the base, in CSS px.
    base: f32,
    /// Width of the pair: the wider of the base and the annotation.
    run: f32,
}

pub(crate) struct RubyPlan {
    pairs: Vec<RubyPair>,
    /// The overhang into the content before the ruby, in CSS px.
    overhang_start: f32,
    /// The overhang into the content after it.
    overhang_end: f32,
    /// The text indent that puts the first base in place, in CSS px.
    pub(crate) indent: f32,
}

fn floor_to_layout_unit(value: f32) -> f32 {
    (value * 64.0).floor() / 64.0
}

impl LayoutPassState<'_> {
    pub(crate) fn is_ruby(&self, node_id: NodeId) -> bool {
        self.nodes[node_id]
            .display_style()
            .is_some_and(|d| d.inside() == DisplayInside::Ruby)
    }

    fn is_ruby_text(&self, node_id: NodeId) -> bool {
        self.nodes[node_id]
            .display_style()
            .is_some_and(|d| d.inside() == DisplayInside::RubyText)
    }

    /// Whether the ruby has content beside it, on the side before it (`before`) or after it,
    /// into which a wide annotation may overhang: any text or inline content other than
    /// another ruby.
    fn ruby_has_neighbour(&self, node_id: NodeId, before: bool) -> bool {
        let Some(parent) = self.nodes[node_id].parent else {
            return false;
        };
        let siblings = &self.nodes[parent].children;
        let Some(position) = siblings.iter().position(|&id| id == node_id) else {
            return false;
        };
        let mut candidates: Box<dyn Iterator<Item = &NodeId>> = if before {
            Box::new(siblings[..position].iter().rev())
        } else {
            Box::new(siblings[position + 1..].iter())
        };
        candidates.find_map(|&id| {
            let node = &self.nodes[id];
            match &node.data {
                NodeData::Comment { .. } => None,
                NodeData::Text(text) => (!text.content.is_empty()).then_some(true),
                NodeData::Element(_) | NodeData::AnonymousBlock(_) => {
                    match node.display_style() {
                        Some(d) if d.inside() == DisplayInside::None => None,
                        Some(d) if d.inside() == DisplayInside::Ruby => Some(false),
                        _ => Some(true),
                    }
                }
                _ => None,
            }
        }) == Some(true)
    }

    /// Plan the ruby's layout once its inline boxes are measured: the annotations take no
    /// space on the base's line; the bases are measured and set apart as their pairs require
    /// (the `<rt>` boxes, after their bases, become the gaps). Returns `None` for a ruby without
    /// annotations. The caller indents the line by [`RubyPlan::indent`].
    pub(crate) fn plan_ruby(
        &self,
        node_id: NodeId,
        layout: &mut parley::Layout<TextBrush>,
        scale: f32,
    ) -> Option<RubyPlan> {
        let annotations: Vec<(usize, NodeId, f32)> = layout
            .inline_boxes()
            .enumerate()
            .filter_map(|(index, ibox)| {
                let id = NodeId::from_u64(ibox.id);
                self.is_ruby_text(id).then_some((index, id, ibox.width / scale))
            })
            .collect();
        if annotations.is_empty() {
            return None;
        }
        for &(index, ..) in &annotations {
            layout.edit_inline_box(index, |ibox| {
                ibox.width = 0.0;
                ibox.height = 0.0;
                ibox.baseline = Some(0.0);
            });
        }
        // Measure the bases: with the annotations out of the way, each base ends where its
        // annotation's box is.
        layout.set_text_indent(0.0, IndentOptions::default());
        layout.break_all_lines(None);
        let mut ends: Vec<(u64, f32)> = Vec::new();
        for line in layout.lines() {
            for item in line.items() {
                if let PositionedLayoutItem::InlineBox(ibox) = item {
                    ends.push((ibox.id, ibox.x / scale));
                }
            }
        }
        let mut start = 0.0;
        let mut pairs = Vec::with_capacity(annotations.len());
        let mut annotation_widths = Vec::with_capacity(annotations.len());
        for &(box_index, rt, annotation) in &annotations {
            let end = ends
                .iter()
                .find(|(id, _)| *id == rt.as_u64())
                .map_or(start, |&(_, x)| x);
            let base = (end - start).max(0.0);
            start = end;
            pairs.push(RubyPair { rt, box_index, base, run: base.max(annotation) });
            annotation_widths.push(annotation);
        }

        let half_font = |rt: NodeId| {
            self.nodes[rt]
                .primary_styles()
                .map_or(0.0, |s| s.slow_clone_font_size().used_size().px() / 2.0)
        };
        let overhang = |pair: &RubyPair| (pair.run - pair.base) / 2.0;
        let first = &pairs[0];
        let last = &pairs[pairs.len() - 1];
        let overhang_start = if self.ruby_has_neighbour(node_id, true) {
            overhang(first).min(half_font(first.rt))
        } else {
            0.0
        };
        let overhang_end = if self.ruby_has_neighbour(node_id, false) {
            overhang(last).min(half_font(last.rt))
        } else {
            0.0
        };

        // The space between consecutive bases: the rest of one pair and the start of the next
        let count = pairs.len();
        for i in 0..count {
            let after = (pairs[i].run - pairs[i].base) / 2.0;
            let gap = if i + 1 < count {
                after + (pairs[i + 1].run - pairs[i + 1].base) / 2.0
            } else {
                (after - overhang_end).max(0.0)
            };
            layout.edit_inline_box(pairs[i].box_index, |ibox| ibox.width = gap * scale);
        }
        let indent = (pairs[0].run - pairs[0].base) / 2.0 - overhang_start;
        Some(RubyPlan { pairs, overhang_start, overhang_end, indent })
    }

    /// Place the annotations of a ruby laid out by `plan`, once its line is laid out: each over
    /// its base on the top of the base's content, spread over its pair. Records how far they
    /// reach above the ruby's border box for the line the ruby sits on.
    pub(crate) fn place_ruby_annotations(
        &mut self,
        node_id: NodeId,
        layout: &parley::Layout<TextBrush>,
        block_offset: f32,
        plan: &RubyPlan,
        content_left: f32,
        content_top: f32,
    ) {
        let scale = layout.scale();
        let Some(line) = layout.lines().next() else {
            return;
        };
        // The annotations sit on the top of the base's content area: the ruby's first available
        // font's ascent above the baseline (not the top of an `<rb>` box or a taller fallback)
        let ascent = layout.root_content_extents().map_or(0.0, |(a, _)| a);
        // WebKit 21624 rounds each font extent in CSS pixels before
        // positioning the annotation, including on a fractional line.
        let whole = crate::stylo::whole_css_metrics();
        let ascent = if whole { (ascent / scale).round() * scale } else { ascent };
        let base_top = content_top + block_offset + (line.metrics().baseline - ascent) / scale;
        let mut ends: Vec<(u64, f32)> = Vec::new();
        for item in line.items() {
            if let PositionedLayoutItem::InlineBox(ibox) = item {
                ends.push((ibox.id, ibox.x / scale));
            }
        }

        let mut over: f32 = 0.0;
        let mut previous_run_end = -plan.overhang_start;
        for pair in &plan.pairs {
            // The pair begins where its base begins, less half the space it adds to the base
            let base_end = ends
                .iter()
                .find(|(id, _)| *id == pair.rt.as_u64())
                .map(|&(_, x)| x);
            let run_left = match base_end {
                Some(end) => end - pair.base - (pair.run - pair.base) / 2.0,
                None => previous_run_end,
            };
            previous_run_end = run_left + pair.run;

            let Some(text) = self.nodes[pair.rt]
                .data
                .downcast_element_mut()
                .and_then(|el| el.inline_layout_data.as_mut())
            else {
                continue;
            };
            let rt_scale = text.layout.scale();
            // The annotation is as tall as the content area of its fonts: the first available
            // font's and those its text is set in
            let (mut ascent, mut descent) = text
                .layout
                .root_content_extents()
                .map_or((0.0, 0.0), |(a, d)| (a / rt_scale, d / rt_scale));
            let mut baseline = None;
            for rt_line in text.layout.lines() {
                baseline.get_or_insert(rt_line.metrics().baseline / rt_scale);
                for item in rt_line.items() {
                    if let PositionedLayoutItem::GlyphRun(run) = item {
                        let metrics = run.run().font_metrics();
                        ascent = ascent.max(metrics.ascent / rt_scale);
                        descent = descent.max(metrics.content_descent / rt_scale);
                    }
                }
            }
            if whole {
                ascent = ascent.round();
                descent = descent.round();
            }
            let height = floor_to_layout_unit(ascent + descent);
            text.layout.distribute_space_around(pair.run * rt_scale);
            // Put the text's baseline its ascent below the top of the annotation box
            text.block_offset = baseline.map_or(0.0, |b| ascent - b);

            let top = base_top - height;
            over = over.max(-top);
            let rt_layout = self.nodes[pair.rt].unrounded_layout_mut();
            rt_layout.location.x = content_left + run_left;
            rt_layout.location.y = top;
            rt_layout.size.width = pair.run;
            rt_layout.size.height = height;
        }
        if let Some(el) = self.nodes[node_id].data.downcast_element_mut() {
            el.ruby_annotation_over = over.max(0.0);
            el.ruby_overhang = plan.overhang_start + plan.overhang_end;
        }
    }
}
