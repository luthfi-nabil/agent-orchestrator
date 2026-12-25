//! Iced's pointer buttons are absent from the tab chain. Add focus and keyboard
//! activation while delegating pointer events and drawing to the shared button.
use crate::{app::Message, theme::*, ui::*};
use iced::advanced::{
    layout, mouse, renderer,
    widget::{operation::Focusable, tree, Operation, Tree},
    Clipboard, Layout, Renderer as _, Shell, Widget,
};
use iced::{
    keyboard::{self, key::Named, Key},
    Event, Length, Rectangle, Renderer, Size, Theme,
};

#[derive(Default)]
struct Focus(bool);
impl Focusable for Focus {
    fn is_focused(&self) -> bool {
        self.0
    }
    fn focus(&mut self) {
        self.0 = true
    }
    fn unfocus(&mut self) {
        self.0 = false
    }
}

struct Control<'a> {
    inner: El<'a>,
    message: Message,
    tokens: Tokens,
}

pub(super) fn button<'a>(t: &Tokens, name: String, kind: Btn, message: Option<Message>) -> El<'a> {
    let inner = btn_sm(t, name, kind, message.clone());
    match message {
        Some(message) => El::new(Control {
            inner,
            message,
            tokens: *t,
        }),
        None => inner,
    }
}

impl Widget<Message, Theme, Renderer> for Control<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Focus>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(Focus::default())
    }
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.inner)]
    }
    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.inner));
    }
    fn size(&self) -> Size<Length> {
        self.inner.as_widget().size()
    }
    fn layout(&mut self, tree: &mut Tree, r: &Renderer, limits: &layout::Limits) -> layout::Node {
        self.inner
            .as_widget_mut()
            .layout(&mut tree.children[0], r, limits)
    }
    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        op: &mut dyn Operation,
    ) {
        op.focusable(None, layout.bounds(), tree.state.downcast_mut::<Focus>());
        self.inner
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, op);
    }
    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        r: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let focus = tree.state.downcast_mut::<Focus>();
        if matches!(
            event,
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
        ) {
            focus.unfocus();
        }
        if focus.0
            && matches!(
                event,
                Event::Keyboard(keyboard::Event::KeyPressed {
                    key: Key::Named(Named::Enter | Named::Space),
                    repeat: false,
                    ..
                })
            )
        {
            shell.publish(self.message.clone());
            shell.capture_event();
            return;
        }
        self.inner.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            r,
            clipboard,
            shell,
            viewport,
        );
    }
    fn draw(
        &self,
        tree: &Tree,
        r: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.inner
            .as_widget()
            .draw(&tree.children[0], r, theme, style, layout, cursor, viewport);
        if tree.state.downcast_ref::<Focus>().0 {
            r.fill_quad(
                renderer::Quad {
                    bounds: layout.bounds(),
                    border: iced::Border {
                        width: 2.,
                        color: self.tokens.focus,
                        radius: R_SM.into(),
                    },
                    ..Default::default()
                },
                iced::Color::TRANSPARENT,
            );
        }
    }
    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        v: &Rectangle,
        r: &Renderer,
    ) -> mouse::Interaction {
        self.inner
            .as_widget()
            .mouse_interaction(&tree.children[0], layout, cursor, v, r)
    }
}

// Focus traversal visits content coordinates. Keep the focused row inside the viewport,
// including Shift+Tab back from the bottom of a stacked phone-sized layout.
use iced::advanced::widget::operation::{scrollable::AbsoluteOffset, Outcome, Scrollable};
use iced::widget::Id;
use iced::Vector;

#[derive(Default)]
struct Reveal {
    viewport: Option<(Rectangle, f32)>,
    target: Option<f32>,
}
impl Operation<f32> for Reveal {
    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        _: Rectangle,
        translation: Vector,
        _: &mut dyn Scrollable,
    ) {
        if id == Some(&Id::from("bot-scroll")) {
            self.viewport = Some((bounds, translation.y));
        }
    }
    fn focusable(&mut self, _: Option<&Id>, bounds: Rectangle, state: &mut dyn Focusable) {
        let Some((viewport, offset)) = self.viewport else {
            return;
        };
        if !state.is_focused() {
            return;
        }
        let top = bounds.y - viewport.y;
        let bottom = top + bounds.height;
        if top < offset + SP_2 || bottom > offset + viewport.height - SP_2 {
            self.target = Some((top - viewport.height * 0.35).max(0.));
        }
    }
    fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation<f32>)) {
        visit(self);
    }
    fn finish(&self) -> Outcome<f32> {
        self.target.map_or(Outcome::None, Outcome::Some)
    }
}

pub(crate) fn reveal() -> iced::Task<Message> {
    iced::advanced::widget::operate(Reveal::default()).then(|y| {
        iced::widget::operation::scroll_to(
            "bot-scroll",
            AbsoluteOffset {
                x: None,
                y: Some(y),
            },
        )
    })
}
