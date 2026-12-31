//! What the window hears: the keys that no control took, its size, whether it is
//! the one in use, and the next picture while something moves. It also makes each
//! picture a whole one: see [`cover`].
//!
//! It is a widget around everything and not a subscription. iced keeps 100 events
//! at most for a subscription, and each move of the mouse is one. After a moment
//! without an answer, a fast mouse fills that queue, and what comes next is lost:
//! a key, or the picture that a page waits for to go on.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell, mouse, overlay, renderer};
use iced::time::Instant;
use iced::widget::canvas::{Frame, Path};
use iced::{Color, Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector};
use iced::{event, window};

pub struct Hear<'a, Message> {
    pub content: Element<'a, Message>,
    /// What an event means, once the content has seen it.
    pub tell: fn(&Event, event::Status) -> Option<Message>,
    /// Told before each picture, as long as something moves.
    pub on_frame: Option<fn(Instant) -> Message>,
}

/// The last picture that was told. iced asks for the same one again after a message.
#[derive(Default)]
struct Told(Option<Instant>);

/// Marks the whole window as changed. The processor only draws again what iced
/// (0.14) says has changed, and iced is wrong about two things: a line has no width,
/// so its edges stay, and a text that takes the rank of a drawing is looked for
/// beside that drawing, so its words are cut. Two points in the corners, which nobody
/// sees, make the place of the whole.
fn cover(renderer: &mut Renderer, window: Size) {
    use iced::advanced::graphics::geometry::Renderer as _;
    let points = Path::new(|path| {
        let last = Point::new(window.width - 1.0, window.height - 1.0);
        for corner in [Point::ORIGIN, last] {
            path.rectangle(corner, Size::new(1.0, 1.0));
        }
    });
    let mut frame = Frame::new(renderer, window);
    frame.fill(&points, Color::TRANSPARENT);
    renderer.draw_geometry(frame.into_geometry());
}

/// It has no place of its own: the rest is the content's.
impl<Message> Widget<Message, Theme, Renderer> for Hear<'_, Message> {
    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        if let Some(message) = (self.tell)(event, shell.event_status()) {
            shell.publish(message);
        }
        if let Event::Window(window::Event::RedrawRequested(now)) = event
            && let Some(on_frame) = self.on_frame
        {
            shell.request_redraw();
            let told = &mut tree.state.downcast_mut::<Told>().0;
            if told.replace(*now) != Some(*now) {
                shell.publish(on_frame(*now));
            }
        }
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Told>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Told::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let content = self.content.as_widget_mut();
        content.layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let content = self.content.as_widget_mut();
        content.operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        let content = self.content.as_widget();
        content.mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        cover(renderer, layout.bounds().size());
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let content = self.content.as_widget_mut();
        content.overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a, Message: 'a> From<Hear<'a, Message>> for Element<'a, Message> {
    fn from(hear: Hear<'a, Message>) -> Self {
        Self::new(hear)
    }
}
