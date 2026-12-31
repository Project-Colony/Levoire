//! Reaches every button with the keyboard. iced 0.14 only gives the focus to
//! text fields: this widget walks over the buttons inside it with Tab, shows
//! where it is, and presses them with Enter or Space.

use colony_ui::theme::Palette;
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Shell, Widget, mouse, overlay, renderer};
use iced::keyboard::{self, Key, Modifiers, key::Named};
use iced::{Border, Color, Element, Event, Length, Point, Rectangle, Size, Vector, window};

/// Two buttons next to each other are told apart by the space between them.
/// None is narrower than this.
const NARROWEST_SPACE: f32 = 3.0;

pub struct TabOrder<'a, Message> {
    content: Element<'a, Message>,
    /// Called with how far to scroll to show the button in focus.
    on_hidden: Option<fn(f32) -> Message>,
    /// Called when a button takes the keyboard, or gives it back.
    on_focus: Option<fn(bool) -> Message>,
    is_other_screen: bool,
}

#[derive(Default)]
struct State {
    focused: Option<Rectangle>,
    is_other_screen: bool,
}

/// Makes the buttons of `content` reachable with Tab.
pub fn tab_order<'a, Message>(content: impl Into<Element<'a, Message>>) -> TabOrder<'a, Message> {
    TabOrder {
        content: content.into(),
        on_hidden: None,
        on_focus: None,
        is_other_screen: false,
    }
}

impl<Message> TabOrder<'_, Message> {
    /// For what is inside a scrollable.
    pub fn on_hidden(mut self, message: fn(f32) -> Message) -> Self {
        self.on_hidden = Some(message);
        self
    }

    /// For what shows a focus of its own.
    pub fn on_focus(mut self, message: fn(bool) -> Message) -> Self {
        self.on_focus = Some(message);
        self
    }

    /// Which of two screens this is: the focus does not go from one to the other.
    pub fn on_other_screen(mut self, is_other: bool) -> Self {
        self.is_other_screen = is_other;
        self
    }

    fn give_focus(&self, tree: &mut Tree, to: Option<Rectangle>, shell: &mut Shell<'_, Message>) {
        let focused = &mut tree.state.downcast_mut::<State>().focused;
        if focused.is_some() != to.is_some()
            && let Some(message) = self.on_focus
        {
            shell.publish(message(to.is_some()));
        }
        *focused = to;
        shell.request_redraw();
    }

    /// The buttons, in the order they are drawn in.
    fn buttons(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> Vec<Rectangle> {
        let is_button = |point: Point| {
            self.content.as_widget().mouse_interaction(
                &tree.children[0],
                layout,
                mouse::Cursor::Available(point),
                viewport,
                renderer,
            ) == mouse::Interaction::Pointer
        };
        let mut buttons = Vec::new();
        let mut left = vec![layout];
        while let Some(layout) = left.pop() {
            if is_all_button(layout.bounds(), &is_button) {
                buttons.push(layout.bounds());
            } else {
                let children: Vec<_> = layout.children().collect();
                left.extend(children.into_iter().rev());
            }
        }
        buttons
    }

    /// Sends events to the content as if the pointer was on the button.
    #[expect(clippy::too_many_arguments, reason = "they are those of `update`")]
    fn act(
        &mut self,
        events: &[Event],
        on: Rectangle,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        for event in events {
            // An event captured by a button must not stop the next one.
            let mut messages = Vec::new();
            let mut local = Shell::new(&mut messages);
            self.content.as_widget_mut().update(
                &mut tree.children[0],
                event,
                layout,
                mouse::Cursor::Available(on.center()),
                renderer,
                clipboard,
                &mut local,
                viewport,
            );
            shell.merge(local, |message| message);
        }
        shell.capture_event();
        shell.request_redraw();
    }
}

/// Whether the pointer would press something anywhere on `bounds`.
fn is_all_button(bounds: Rectangle, is_button: &impl Fn(Point) -> bool) -> bool {
    if bounds.width < 4.0 || bounds.height < 4.0 || !is_button(bounds.center()) {
        return false;
    }
    let steps = |length: f32| {
        let count = (length / NARROWEST_SPACE).ceil();
        (0..=count as usize).map(move |step| (step as f32 / count).clamp(0.01, 0.99) * length)
    };
    steps(bounds.width).all(|x| is_button(Point::new(bounds.x + x, bounds.center_y())))
        && steps(bounds.height).all(|y| is_button(Point::new(bounds.center_x(), bounds.y + y)))
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for TabOrder<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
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

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        if std::mem::replace(&mut state.is_other_screen, self.is_other_screen)
            != self.is_other_screen
        {
            self.give_focus(tree, None, shell);
        }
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
        if shell.is_event_captured() {
            return;
        }

        let mut focused = tree.state.downcast_ref::<State>().focused;
        // The button can have left with what it did, or another one is there now.
        if let Some(on) = focused
            && matches!(
                event,
                Event::Keyboard(keyboard::Event::KeyPressed { .. })
                    | Event::Window(window::Event::RedrawRequested(_))
            )
        {
            let buttons = self.buttons(tree, layout, viewport, renderer);
            focused = place_of(&buttons, on).map(|place| buttons[place]);
            if focused != Some(on) {
                self.give_focus(tree, focused, shell);
            }
        }
        match event {
            Event::Keyboard(keyboard::Event::KeyPressed {
                key,
                modifiers,
                repeat,
                ..
            }) => {
                match (key, focused) {
                    (Key::Named(Named::Tab), _) if !modifiers.command() => {
                        let buttons = self.buttons(tree, layout, viewport, renderer);
                        if buttons.is_empty() {
                            return;
                        }
                        let next = next(&buttons, focused, modifiers.shift());
                        self.give_focus(tree, next, shell);
                        if let (Some(message), Some(next)) = (self.on_hidden, next) {
                            let distance = distance_to_show(next, *viewport);
                            if distance != 0.0 {
                                shell.publish(message(distance));
                            }
                        }
                        shell.capture_event();
                    }
                    // Held down, they press the button once.
                    (Key::Named(Named::Enter | Named::Space), Some(_)) if *repeat => {
                        shell.capture_event();
                    }
                    (Key::Named(Named::Enter | Named::Space), Some(on)) => {
                        let events = [
                            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
                        ];
                        self.act(
                            &events, on, tree, layout, renderer, clipboard, shell, viewport,
                        );
                    }
                    // A drop-down list goes to its next value with Ctrl and
                    // the wheel, and has no key for it.
                    (Key::Named(side @ (Named::ArrowLeft | Named::ArrowRight)), Some(on)) => {
                        let y = if *side == Named::ArrowLeft { 1.0 } else { -1.0 };
                        let hold = |modifiers| {
                            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers))
                        };
                        let events = [
                            hold(Modifiers::COMMAND),
                            Event::Mouse(mouse::Event::WheelScrolled {
                                delta: mouse::ScrollDelta::Lines { x: 0.0, y },
                            }),
                            hold(*modifiers),
                        ];
                        self.act(
                            &events, on, tree, layout, renderer, clipboard, shell, viewport,
                        );
                    }
                    // The other keys belong to what is around the buttons.
                    (
                        Key::Named(
                            Named::ArrowUp
                            | Named::ArrowDown
                            | Named::Home
                            | Named::End
                            | Named::PageUp
                            | Named::PageDown
                            | Named::Escape,
                        ),
                        Some(_),
                    ) => {
                        self.give_focus(tree, None, shell);
                    }
                    _ => {}
                }
            }
            // The buttons move, or the pointer takes over.
            Event::Window(window::Event::Resized(_))
            | Event::Mouse(mouse::Event::ButtonPressed(_))
                if focused.is_some() =>
            {
                self.give_focus(tree, None, shell);
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        use iced::advanced::Renderer as _;

        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
        if let Some(focused) = tree.state.downcast_ref::<State>().focused {
            renderer.with_layer(*viewport, |renderer| {
                // Two lines: one of them shows on any color, that of a
                // selected button included.
                for (color, further, radius) in [
                    (Palette::BG_PRIMARY(), 0.0, 9.0),
                    (Palette::TEXT_PRIMARY(), 2.0, 11.0),
                ] {
                    let mut ring = focus_ring(focused.expand(further));
                    ring.border = Border {
                        color,
                        width: 2.0,
                        radius: radius.into(),
                    };
                    renderer.fill_quad(ring, Color::TRANSPARENT);
                }
            });
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

/// The line around what has the focus of the keyboard.
pub fn focus_ring(around: Rectangle) -> renderer::Quad {
    renderer::Quad {
        bounds: around.expand(2.0),
        border: Border {
            color: Palette::ACCENT(),
            width: 2.0,
            radius: 8.0.into(),
        },
        ..renderer::Quad::default()
    }
}

/// Which button has the focus. It can have changed size since, not place.
fn place_of(buttons: &[Rectangle], focused: Rectangle) -> Option<usize> {
    buttons
        .iter()
        .position(|button| button.contains(focused.center()) || focused.contains(button.center()))
}

/// The button after the one in focus, and around again after the last.
fn next(buttons: &[Rectangle], focused: Option<Rectangle>, backward: bool) -> Option<Rectangle> {
    let count = buttons.len();
    let current = focused.and_then(|focused| place_of(buttons, focused));
    let next = match (current, backward) {
        (None, false) => 0,
        (None, true) => count.checked_sub(1)?,
        (Some(current), false) => (current + 1) % count,
        (Some(current), true) => (current + count - 1) % count,
    };
    buttons.get(next).copied()
}

/// How far to scroll for `button` to be in `viewport`, with some space around.
fn distance_to_show(button: Rectangle, viewport: Rectangle) -> f32 {
    const AROUND: f32 = 24.0;
    let above = button.y - AROUND - viewport.y;
    let below = button.y + button.height + AROUND - viewport.y - viewport.height;
    if above < 0.0 { above } else { below.max(0.0) }
}

impl<'a, Message: 'a> From<TabOrder<'a, Message>> for Element<'a, Message> {
    fn from(order: TabOrder<'a, Message>) -> Self {
        Element::new(order)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use colony_ui::Typography;
    use colony_ui::widgets;
    use iced::widget::{button, column, mouse_area, row, space, stack, text};
    use iced_test::simulator;

    /// Presses the keys, and gives the messages.
    fn press(keys: &[Named]) -> Vec<i32> {
        let list = widgets::dropdown(
            &Typography::current(),
            [(10, "ten".to_string()), (11, "eleven".to_string())],
            &10,
            |value| value,
        );
        let mut ui = simulator(tab_order(column![
            row![
                button(row![text("a"), text("b")]).on_press(1),
                button("c").on_press(2),
                button("off"),
            ]
            .spacing(4),
            text("not a button"),
            list,
        ]));
        for key in keys {
            ui.tap_key(*key);
        }
        ui.into_messages().collect()
    }

    #[test]
    fn tab_goes_over_the_buttons_and_enter_presses_them() {
        use Named::{ArrowRight, ArrowUp, Enter, Space, Tab};

        assert_eq!(press(&[Enter]), [0; 0]);
        assert_eq!(press(&[Tab, Enter, Tab, Space]), [1, 2]);
        assert_eq!(press(&[Tab, Tab, Tab, ArrowRight]), [11], "the list");
        assert_eq!(press(&[Tab, Tab, Tab, Tab, Enter]), [1], "around again");
        assert_eq!(press(&[Tab, ArrowUp, Enter]), [0; 0], "the arrows leave");
    }

    /// Shows one screen after the other in one window, each with its keys, and gives
    /// the messages.
    fn go_through(screens: Vec<(TabOrder<'_, i32>, Vec<Event>)>) -> Vec<i32> {
        use iced_test::core::renderer::Headless;
        use iced_test::runtime::user_interface::{Cache, UserInterface};

        let new = iced::Renderer::new(iced::Font::DEFAULT, 16.0.into(), Some("tiny-skia"));
        let runtime = tokio::runtime::Builder::new_current_thread().build();
        let mut renderer = runtime.unwrap().block_on(new).unwrap();
        let mut messages = Vec::new();
        let mut cache = Cache::new();
        for (content, events) in screens {
            let size = Size::new(200.0, 200.0);
            let mut ui =
                UserInterface::build(content, size, std::mem::take(&mut cache), &mut renderer);
            let mut clipboard = iced::advanced::clipboard::Null;
            let nowhere = mouse::Cursor::Unavailable;
            let _ = ui.update(
                &events,
                nowhere,
                &mut renderer,
                &mut clipboard,
                &mut messages,
            );
            cache = ui.into_cache();
        }
        messages
    }

    fn taps(keys: &[Named]) -> Vec<Event> {
        let tap = |key: &Named| iced_test::simulator::tap_key(*key, None);
        keys.iter().flat_map(tap).collect()
    }

    /// The offer of the next chapter leaves once it is pressed. The space bar is
    /// then for the pages.
    #[test]
    fn a_button_that_left_does_not_keep_the_keyboard() {
        let page = || mouse_area(space().width(200).height(200)).on_press(0);
        let offer = stack![page(), button("next").on_press(1)];
        let messages = go_through(vec![
            (tab_order(offer), taps(&[Named::Tab, Named::Enter])),
            (tab_order(stack![page()]), taps(&[Named::Space])),
        ]);
        assert_eq!(messages, [1]);
    }

    /// The line was drawn around the place of a button that had left, between two
    /// others, and Enter pressed neither.
    #[test]
    fn the_focus_is_on_a_button_and_never_between_two() {
        let first = || tab_order(button(space().width(50).height(90)).on_press(0));
        let others = || {
            let small = |message| button(space().width(50).height(20)).on_press(message);
            tab_order(column![small(1), small(2)].spacing(10))
        };
        let go = |others| {
            go_through(vec![
                (first(), taps(&[Named::Tab])),
                (others, taps(&[Named::Enter])),
            ])
        };
        assert_eq!(go(others()), [1]);
        assert_eq!(go(others().on_other_screen(true)), [0; 0]);
    }

    #[test]
    fn a_button_under_the_edge_is_scrolled_to() {
        let window = Rectangle::new(Point::new(0.0, 100.0), Size::new(200.0, 300.0));
        let button = |y| Rectangle::new(Point::new(0.0, y), Size::new(50.0, 30.0));
        assert_eq!(distance_to_show(button(200.0), window), 0.0);
        assert_eq!(distance_to_show(button(60.0), window), -64.0);
        assert_eq!(distance_to_show(button(390.0), window), 44.0);
    }
}
