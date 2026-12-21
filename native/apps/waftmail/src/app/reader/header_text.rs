//! The open mail's subject and the names and addresses in its recipient details, which can be
//! selected and copied as the app's `waftmail-selectable` subject and `<dl>` are in WebKit
//! (ThreadReader.tsx, MessageRecipients.tsx). One selection at a time: a press on one text
//! ends the selection in the others, and a press anywhere else in the window ends it.

use std::cell::{Cell, RefCell};

use gpui::{prelude::*, Context, Div, FocusHandle, MouseButton, SharedString, Stateful, Window};

use crate::app::selectable::{selectable, selectable_text_drawn, Selectable};
use crate::app::WaftApp;
use crate::theme::Theme;

pub(crate) struct HeaderText {
    /// What a press on one of the texts focuses. The selection is drawn in the highlight
    /// colour and ⌘C copies it while this has the focus.
    pub focus: FocusHandle,
    subject: Selectable,
    /// The recipient details' texts, in the order they are drawn.
    people: RefCell<Vec<Selectable>>,
    /// Whether `focus` has the focus in an active window, read once a frame.
    active: Cell<bool>,
}

impl HeaderText {
    pub fn new(cx: &mut Context<WaftApp>) -> Self {
        HeaderText { focus: cx.focus_handle(), subject: selectable(), people: Default::default(), active: Cell::new(false) }
    }

    /// Before a frame is drawn: whether the selection is the active one. Once the focus has
    /// gone elsewhere (a press on the body, the list, a field) nothing is selected here.
    pub fn note(&self, window: &Window) {
        let focused = self.focus.is_focused(window);
        self.active.set(focused && window.is_window_active());
        if !focused {
            self.clear();
        }
    }

    pub fn clear(&self) {
        self.subject.borrow_mut().clear();
        for text in self.people.borrow().iter() {
            text.borrow_mut().clear();
        }
    }

    /// The text selected while these have the focus.
    pub fn selected(&self, window: &Window) -> Option<String> {
        if !self.focus.is_focused(window) {
            return None;
        }
        self.subject.borrow().selected().or_else(|| self.people.borrow().iter().find_map(|text| text.borrow().selected()))
    }

    /// The subject. Size, weight and colour come from the element it is put in.
    pub fn subject(&self, text: impl Into<SharedString>, t: &Theme) -> Stateful<Div> {
        self.text("reader-subject", self.subject.clone(), text, t).track_focus(&self.focus)
    }

    /// The `ix`th text of the recipient details (a name or an address).
    pub fn person(&self, ix: usize, text: impl Into<SharedString>, t: &Theme) -> Stateful<Div> {
        let state = {
            let mut people = self.people.borrow_mut();
            while people.len() <= ix {
                people.push(selectable());
            }
            people[ix].clone()
        };
        self.text(("reader-recipient-text", ix), state, text, t)
    }

    fn text(&self, id: impl Into<gpui::ElementId>, state: Selectable, text: impl Into<SharedString>, t: &Theme) -> Stateful<Div> {
        let others: Vec<Selectable> = std::iter::once(self.subject.clone())
            .chain(self.people.borrow().iter().cloned())
            .filter(|other| !std::rc::Rc::ptr_eq(other, &state))
            .collect();
        selectable_text_drawn(id, &state, text, &self.focus, t, self.active.get()).on_mouse_down(MouseButton::Left, move |_, _, _| {
            for other in &others {
                other.borrow_mut().clear();
            }
        })
    }

    #[cfg(test)]
    pub(crate) fn texts(&self) -> (Selectable, Vec<Selectable>) {
        (self.subject.clone(), self.people.borrow().clone())
    }
}
