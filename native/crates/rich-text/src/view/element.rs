//! The element that draws a [`RichTextEditor`]: measured to the document's height (at least
//! the editor's minimum height), painted from the cached [`DocLayout`].

use std::rc::Rc;

use gpui::{
    fill, point, px, relative, size, App, AvailableSpace, Bounds, DispatchPhase, Element, ElementId, ElementInputHandler, Entity,
    GlobalElementId, InspectorElementId, LayoutId, MouseButton, MouseMoveEvent, MouseUpEvent, Pixels, Style, TextAlign,
    Window,
};

use crate::state::Selection;

use super::layout::{line_height, BlockBox, DocLayout};
use super::{RichTextEditor, CARET_WIDTH};

pub struct EditorElement {
    editor: Entity<RichTextEditor>,
}

impl EditorElement {
    pub fn new(editor: Entity<RichTextEditor>) -> Self {
        EditorElement { editor }
    }
}

impl Element for EditorElement {
    type RequestLayoutState = ();
    type PrepaintState = Option<Rc<DocLayout>>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        _cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        let editor = self.editor.clone();
        let id = window.request_measured_layout(style, move |known, available, window, cx| {
            let width = known.width.unwrap_or(match available.width {
                AvailableSpace::Definite(w) => w,
                _ => px(600.),
            });
            editor.update(cx, |this, _| {
                let layout = this.layout_for(width, window);
                size(width, layout.height.max(this.min_height))
            })
        });
        (id, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        Some(self.editor.update(cx, |this, _| this.layout_for(bounds.size.width, window)))
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(layout) = prepaint.clone() else { return };
        let entity = self.editor.clone();
        let (spelling, spell_painter) = {
            let this = entity.read(cx);
            (this.spelling.clone(), this.spell_painter.clone())
        };
        let (focus, theme, selection, doc, upstream, caret_visible, autoscroll, scroll) = {
            let this = entity.read(cx);
            (
                this.focus_handle.clone(),
                this.theme_for(window),
                this.editor.selection().clone(),
                this.editor.doc().clone(),
                this.upstream,
                this.caret_visible,
                this.autoscroll,
                this.scroll_handle.clone(),
            )
        };
        let focused = focus.is_focused(window);
        window.handle_input(&focus, ElementInputHandler::new(bounds, entity.clone()), cx);

        let origin = bounds.origin;
        let lh = line_height();
        let mask = window.content_mask().bounds;
        let visible = |top: Pixels, bottom: Pixels| origin.y + bottom >= mask.origin.y && origin.y + top <= mask.origin.y + mask.size.height;

        // Selection, behind the text. Rows the selection runs past are filled to the block's
        // edges, as WebKit fills selection gaps.
        let selection_color = if focused { theme.selection } else { theme.selection_inactive };
        let (from, to) = (selection.from(&doc), selection.to(&doc));
        match selection {
            Selection::Node { pos } => {
                for block in &layout.blocks {
                    if let BlockBox::Rule(r) = block {
                        if r.pos == pos {
                            let b = r.bounds;
                            let band = Bounds::new(point(b.origin.x, b.origin.y - px(2.)), size(b.size.width, px(5.)));
                            window.paint_quad(fill(Bounds::new(origin + band.origin, band.size), selection_color));
                        }
                    }
                }
            }
            _ if from != to => {
                for block in &layout.blocks {
                    let BlockBox::Text(t) = block else { continue };
                    if to < t.content_start || from > t.content_end() || !visible(t.origin.y, t.origin.y + t.height) {
                        continue;
                    }
                    for row in &t.rows {
                        let (rs, re) = (t.content_start + row.start, t.content_start + row.end);
                        if to < rs || from > re || (to == rs && from < rs && rs != re) {
                            continue;
                        }
                        let x0 = if from < rs { t.origin.x } else { t.x_for(row, from - t.content_start) };
                        let x1 = if to > re { t.origin.x + t.width } else { t.x_for(row, to - t.content_start) };
                        if x1 > x0 {
                            let rect = Bounds::new(point(origin.x + x0, origin.y + t.origin.y + row.y), size(x1 - x0, lh));
                            window.paint_quad(fill(rect, selection_color));
                        }
                    }
                }
            }
            _ => {}
        }

        for (bar, color) in &layout.bars {
            if visible(bar.origin.y, bar.origin.y + bar.size.height) {
                window.paint_quad(fill(Bounds::new(origin + bar.origin, bar.size), *color));
            }
        }

        for block in &layout.blocks {
            match block {
                BlockBox::Rule(r) => {
                    window.paint_quad(fill(Bounds::new(origin + r.bounds.origin, r.bounds.size), r.color));
                }
                BlockBox::Text(t) => {
                    if !visible(t.origin.y, t.origin.y + t.height) {
                        continue;
                    }
                    let mut y = px(0.);
                    for line in &t.lines {
                        let at = point(origin.x + t.origin.x, origin.y + t.origin.y + y);
                        let _ = line.paint(at, lh, t.align, None, window, cx);
                        y += lh * (line.wrap_boundaries.len() + 1) as f32;
                    }
                    if let Some((marker, at)) = &t.marker {
                        let _ = marker.paint(origin + *at, lh, TextAlign::Left, None, window, cx);
                    }
                }
            }
        }

        // The host's spelling marks, over the text (WebKit draws its markers after the text).
        if let Some(painter) = spell_painter.filter(|_| !spelling.is_empty()) {
            for block in &layout.blocks {
                let BlockBox::Text(t) = block else { continue };
                if !visible(t.origin.y, t.origin.y + t.height) {
                    continue;
                }
                for (range, grammar) in &spelling {
                    if range.end <= t.content_start || range.start >= t.content_end() {
                        continue;
                    }
                    for row in &t.rows {
                        let (a, b) = (range.start.max(t.content_start + row.start), range.end.min(t.content_start + row.end));
                        let Some(line) = t.lines.get(row.seg).filter(|_| a < b) else { continue };
                        let (x0, x1) = (t.x_for(row, a - t.content_start), t.x_for(row, b - t.content_start));
                        let unwrapped = &line.unwrapped_layout;
                        let text_top = origin.y + t.origin.y + row.y + (lh - unwrapped.ascent - unwrapped.descent) / 2.;
                        painter(
                            window,
                            super::SpellRun {
                                x0: origin.x + x0,
                                x1: origin.x + x1,
                                text_top,
                                ascent: unwrapped.ascent,
                                font_size: unwrapped.font_size,
                                grammar: *grammar,
                            },
                        );
                    }
                }
            }
        }

        if let Some((lines, at, _)) = &layout.placeholder {
            let mut y = px(0.);
            for line in lines {
                let _ = line.paint(point(origin.x + at.x, origin.y + at.y + y), lh, TextAlign::Left, None, window, cx);
                y += lh * (line.wrap_boundaries.len() + 1) as f32;
            }
        }

        let head = selection.head(&doc);
        let caret = match selection {
            Selection::Text { anchor, head } if anchor == head => layout.caret_bounds(head, upstream),
            _ => None,
        };
        if let Some(c) = caret {
            if focused && caret_visible {
                let color = layout.text_box_at(head).map(|(_, t)| t.color).unwrap_or(theme.ink);
                let rect = Bounds::new(origin + c.origin, size(px(CARET_WIDTH), c.size.height));
                window.paint_quad(fill(rect, color));
            }
        }

        // Keep the caret (or the selection's head) in view in the host's scroll container.
        if autoscroll {
            if let (Some(handle), Some(c)) = (scroll, layout.caret_bounds(head, upstream).or(caret)) {
                let view = handle.bounds();
                if view.size.height > px(0.) {
                    let (top, bottom) = (origin.y + c.origin.y, origin.y + c.origin.y + c.size.height);
                    let mut offset = handle.offset();
                    let max = handle.max_offset();
                    if bottom > view.origin.y + view.size.height {
                        offset.y -= bottom - (view.origin.y + view.size.height);
                    } else if top < view.origin.y {
                        offset.y += view.origin.y - top;
                    }
                    offset.y = offset.y.min(px(0.)).max(-max.y);
                    if offset != handle.offset() {
                        handle.set_offset(offset);
                        window.refresh();
                    }
                }
            }
        }

        entity.update(cx, |this, _| {
            this.last_bounds = Some(bounds);
            this.autoscroll = false;
        });

        // Dragging keeps selecting outside the editor's bounds.
        let mover = entity.clone();
        window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble || ev.pressed_button != Some(MouseButton::Left) {
                return;
            }
            mover.update(cx, |this, cx| {
                if this.drag.is_some() {
                    this.drag_to(ev.position, window, cx);
                }
            });
        });
        window.on_mouse_event(move |ev: &MouseUpEvent, phase, _window, cx| {
            if phase == DispatchPhase::Bubble && ev.button == MouseButton::Left {
                entity.update(cx, |this, _| this.drag = None);
            }
        });
    }
}
