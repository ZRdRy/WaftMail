//! WAFTMAIL: an element drawn scaled about a point of its box, as CSS `transform: scale()`
//! with a `transform-origin` draws it (see [`Window::with_paint_scale`]).

use crate::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId,
    IntoElement, LayoutId, Pixels, Point, Window, point,
};

/// `child` drawn at `scale` about its centre (`transform: scale(s)`). It takes the place its
/// layout gives it, unscaled; what it paints and where the pointer finds it are scaled. A
/// scale of 1 draws it exactly as without this wrapper.
pub fn scaled(scale: f32, child: impl IntoElement) -> Scaled {
    Scaled {
        child: child.into_any_element(),
        scale,
        origin: point(0.5, 0.5),
    }
}

/// See [`scaled`].
pub struct Scaled {
    child: AnyElement,
    scale: f32,
    origin: Point<f32>,
}

impl Scaled {
    /// The `transform-origin`, as fractions of the box's width and height (`0.5, 0.5` is
    /// `center`, the default; `0.5, 0` is `top`).
    pub fn origin(mut self, x: f32, y: f32) -> Self {
        self.origin = point(x, y);
        self
    }

    fn origin_in(&self, bounds: Bounds<Pixels>) -> Point<Pixels> {
        point(
            bounds.origin.x + bounds.size.width * self.origin.x,
            bounds.origin.y + bounds.size.height * self.origin.y,
        )
    }
}

impl Element for Scaled {
    type RequestLayoutState = ();
    type PrepaintState = ();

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
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        // The child's own box is this element's.
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let origin = self.origin_in(bounds);
        window.with_paint_scale(origin, self.scale, |window| self.child.prepaint(window, cx));
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let origin = self.origin_in(bounds);
        window.with_paint_scale(origin, self.scale, |window| self.child.paint(window, cx));
    }
}
