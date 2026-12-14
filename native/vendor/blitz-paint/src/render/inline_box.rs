//! WAFTMAIL: backgrounds and borders of inline boxes (`<span style="background; padding;
//! border; border-radius">`), painted per line fragment as in browsers.
//!
//! An inline box is split into one fragment per line it is on (CSS 2.1 §9.4.2). Each fragment
//! covers the content area of the inline's font, plus its block-axis padding and border. Its
//! inline-start padding, border and corner radii are on its first fragment only, and the
//! inline-end ones on its last (`box-decoration-break: slice`). Inline layout represents the
//! inline-start and inline-end edges as glued inline boxes (see `blitz_dom::node::inline_edge`),
//! which take up their width in the line.

use anyrender::{AntiAliasing, PaintScene};
use blitz_dom::node::{
    InlineBlockEdges, InlineEdge, InlineFragment, TextBrush, inline_block_edges, inline_edge_parts,
    inline_fragments,
};
use blitz_dom::CopyStyleGetters;
use kurbo::{Insets, Rect, Vec2};
use parley::Layout;
use peniko::Fill;
use style::values::computed::{BorderCornerRadius, CSSPixelLength};

use super::ElementCx;
use super::border::BorderSide;
use crate::color::{Color, ToColorColor as _};
use crate::kurbo_css::{CssBox, NonUniformRoundedRectRadii};

impl ElementCx<'_, '_> {
    /// Paints the background and border of each inline box fragment in `layout`, whose origin
    /// is at `origin` (in scaled pixels) from this inline root's border box. Outer inlines
    /// paint before inner ones, all behind the text.
    pub(crate) fn draw_inline_box_decorations(
        &self,
        scene: &mut impl PaintScene,
        layout: &Layout<TextBrush>,
        origin: Vec2,
    ) {
        let doc = self.context.dom;
        let fragments = inline_fragments(self.node.id, layout, |id| doc.get_node(id));
        if fragments.is_empty() {
            return;
        }

        // Percentages of the inline's padding and margin are of the inline root's width.
        let basis = (self.frame.content_box().width() / self.scale) as f32;
        let scale = self.scale;

        for (index, fragment) in fragments.iter().enumerate() {
            let Some(node) = doc.get_node(fragment.node) else {
                continue;
            };
            let Some(style) = node.primary_styles() else {
                continue;
            };
            let current_color = style.clone_color();
            let background = style
                .get_background()
                .background_color
                .resolve_to_absolute(&current_color)
                .as_srgb_color();
            let border = style.get_border();
            let side = |style, color: &style::values::computed::Color| BorderSide {
                style,
                color: color.resolve_to_absolute(&current_color).as_srgb_color(),
            };
            let visible = |style: style::values::computed::BorderStyle, width: f32| {
                !style.none_or_hidden() && width > 0.0
            };
            let border_top = border.border_top_width.0.to_f32_px();
            let border_bottom = border.border_bottom_width.0.to_f32_px();
            let has_border = visible(border.border_top_style, border_top)
                || visible(border.border_bottom_style, border_bottom)
                || visible(
                    border.border_left_style,
                    border.border_left_width.0.to_f32_px(),
                )
                || visible(
                    border.border_right_style,
                    border.border_right_width.0.to_f32_px(),
                );
            let has_shadow = !style.get_effects().box_shadow.0.is_empty();
            if background == Color::TRANSPARENT && !has_border && !has_shadow {
                continue;
            }

            // Which of the inline's fragments this is: the first one has its inline-start
            // side, and the last one its inline-end side.
            let same_node = |other: &&InlineFragment| other.node == fragment.node;
            let is_first = !fragments[..index]
                .iter()
                .filter(same_node)
                .any(|other| other.line < fragment.line);
            let is_last = !fragments[index + 1..]
                .iter()
                .filter(same_node)
                .any(|other| other.line > fragment.line);
            let start_parts = inline_edge_parts(node, InlineEdge::Start, basis);
            let end_parts = inline_edge_parts(node, InlineEdge::End, basis);
            // An inline whose edge has no width has no edge box; a split inline continued
            // from another block has none in this one.
            let start_present = fragment.has_start_edge
                || (start_parts.width() == 0.0 && is_first && !node.is_split_inline());
            let end_present = fragment.has_end_edge
                || (end_parts.width() == 0.0 && is_last && !node.is_split_inline());

            let rtl = style.clone_direction() == style::computed_values::direction::T::Rtl;
            let (left_present, right_present) = if rtl {
                (end_present, start_present)
            } else {
                (start_present, end_present)
            };
            let (left_parts, right_parts) = if rtl {
                (end_parts, start_parts)
            } else {
                (start_parts, end_parts)
            };
            let (has_left_edge, has_right_edge) = if rtl {
                (fragment.has_end_edge, fragment.has_start_edge)
            } else {
                (fragment.has_start_edge, fragment.has_end_edge)
            };

            let edges = inline_block_edges(node, basis);
            let InlineBlockEdges {
                padding_top,
                padding_bottom,
                border_top,
                border_bottom,
            } = edges;

            let x0 = fragment.x0 as f64
                + if has_left_edge {
                    left_parts.margin as f64 * scale
                } else {
                    0.0
                };
            let x1 = fragment.x1 as f64
                - if has_right_edge {
                    right_parts.margin as f64 * scale
                } else {
                    0.0
                };
            let (y0, y1) = fragment.block_extent(edges, scale as f32);
            let (y0, y1) = (y0 as f64, y1 as f64);
            if !(x1 > x0 && y1 > y0) {
                continue;
            }
            let border_box = Rect::new(x0, y0, x1, y1) + origin;
            let border_insets = Insets {
                x0: if left_present {
                    left_parts.border as f64 * scale
                } else {
                    0.0
                },
                y0: border_top as f64 * scale,
                x1: if right_present {
                    right_parts.border as f64 * scale
                } else {
                    0.0
                },
                y1: border_bottom as f64 * scale,
            };
            let padding_insets = Insets {
                x0: if left_present {
                    left_parts.padding as f64 * scale
                } else {
                    0.0
                },
                y0: padding_top as f64 * scale,
                x1: if right_present {
                    right_parts.padding as f64 * scale
                } else {
                    0.0
                },
                y1: padding_bottom as f64 * scale,
            };
            let resolve_w = CSSPixelLength::new((border_box.width() / scale) as f32);
            let resolve_h = CSSPixelLength::new((border_box.height() / scale) as f32);
            let radius = |radius: &BorderCornerRadius, present: bool| -> Vec2 {
                if !present {
                    return Vec2::ZERO;
                }
                Vec2 {
                    x: scale * radius.0.width.0.resolve(resolve_w).px() as f64,
                    y: scale * radius.0.height.0.resolve(resolve_h).px() as f64,
                }
            };
            let radii = NonUniformRoundedRectRadii {
                top_left: radius(&border.border_top_left_radius, left_present),
                top_right: radius(&border.border_top_right_radius, right_present),
                bottom_right: radius(&border.border_bottom_right_radius, right_present),
                bottom_left: radius(&border.border_bottom_left_radius, left_present),
            };
            let frame = CssBox::new(border_box, border_insets, padding_insets, radii);

            // WAFTMAIL: background images (`background: #fff url(…)`) paint on each fragment as
            // well, positioned in it as in the fragment's own box; the colour alone otherwise.
            let has_image = style
                .get_background()
                .background_image
                .0
                .iter()
                .any(|image| !matches!(image, style::values::generics::image::GenericImage::None));
            if has_image || has_shadow {
                let mut cx = self.context.element_cx(node, *node.final_layout(), self.transform, None);
                cx.frame = frame.clone();
                // WAFTMAIL: an inline's shadow belongs to the fragment's font
                // box, including padding and borders. Slice the shadow at open
                // edges when the same inline continues on another line.
                if has_shadow {
                    let reach = super::UNCLIPPED_REACH;
                    let slice = Rect::new(
                        border_box.x0 - if left_present { reach } else { 0.0 },
                        border_box.y0 - reach,
                        border_box.x1 + if right_present { reach } else { 0.0 },
                        border_box.y1 + reach,
                    );
                    self.context.layer_manager.maybe_with_layer(
                        scene,
                        !left_present || !right_present,
                        peniko::BlendMode::default(),
                        1.0,
                        self.transform,
                        &slice,
                        None,
                        None,
                        |scene| cx.draw_outset_box_shadow(scene),
                    );
                }
                cx.draw_background(scene);
                if has_shadow {
                    cx.draw_inset_box_shadow(scene);
                }
            } else if background != Color::TRANSPARENT {
                scene.fill(
                    Fill::NonZero,
                    self.transform,
                    background,
                    None,
                    &frame.border_box_shape(),
                    AntiAliasing::Enabled,
                );
            }
            if has_border {
                let none = style::values::computed::BorderStyle::None;
                let sides = [
                    side(border.border_top_style, &border.border_top_color),
                    if right_present {
                        side(border.border_right_style, &border.border_right_color)
                    } else {
                        side(none, &border.border_right_color)
                    },
                    side(border.border_bottom_style, &border.border_bottom_color),
                    if left_present {
                        side(border.border_left_style, &border.border_left_color)
                    } else {
                        side(none, &border.border_left_color)
                    },
                ];
                self.draw_border_frame(scene, &frame, sides);
            }
        }
    }
}
