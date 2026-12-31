//! From one view to the next, the processor only draws again the places that iced says
//! have changed. What is on the screen then has to be what drawing everything gives:
//! no line of the view before and no cut word.

use super::*;
use iced::{Rectangle, Renderer};
use iced_tiny_skia::Layer;
use iced_tiny_skia::graphics::{Viewport, damage};
use tiny_skia::{Mask, PixmapMut};

struct Screen {
    bench: Bench,
    viewport: Viewport,
    /// Two pictures that take turns, as in a window: the next one to be drawn still
    /// shows the view before the last.
    pictures: [(Vec<u8>, Vec<Layer>); 2],
}

impl Screen {
    fn new(bench: Bench) -> Self {
        let size = Size::new(bench.app.size.width as u32, bench.app.size.height as u32);
        let mut screen = Self {
            bench,
            viewport: Viewport::with_physical_size(size, 1.0),
            pictures: Default::default(),
        };
        let layers = screen.layers(None);
        let picture = (screen.whole(), layers);
        screen.pictures = [picture.clone(), picture];
        screen
    }

    fn processor(&mut self) -> &mut iced_tiny_skia::Renderer {
        match &mut self.bench.renderer {
            Renderer::Secondary(renderer) => renderer,
            Renderer::Primary(_) => panic!("the tests draw with the processor"),
        }
    }

    fn layers(&mut self, pointer: Option<Point>) -> Vec<Layer> {
        self.bench.show(pointer, &[]);
        self.processor().layers().to_vec()
    }

    fn draw_in(&mut self, pixels: &mut [u8], places: &[Rectangle]) {
        let Size { width, height } = self.viewport.physical_size();
        let ground = self.bench.app.theme().palette().background;
        let viewport = self.viewport.clone();
        self.processor().draw(
            &mut PixmapMut::from_bytes(pixels, width, height).unwrap(),
            &mut Mask::new(width, height).unwrap(),
            &viewport,
            places,
            ground,
        );
    }

    fn whole(&mut self) -> Vec<u8> {
        let Size { width, height } = self.viewport.physical_size();
        let mut pixels = vec![0; (width * height * 4) as usize];
        let everything = Rectangle::with_size(self.viewport.logical_size());
        self.draw_in(&mut pixels, &[everything]);
        pixels
    }

    /// Draws the window again as `present` of iced_tiny_skia does.
    fn go_on(&mut self, told: &str, pointer: Option<Point>) {
        let layers = self.layers(pointer);
        let (mut pixels, before) = std::mem::take(&mut self.pictures[0]);
        let changed = damage::diff(&before, &layers, |layer| vec![layer.bounds], Layer::damage);
        let everything = Rectangle::with_size(self.viewport.logical_size());
        self.draw_in(&mut pixels, &damage::group(changed, everything));
        let whole = self.whole();
        let wrong = pixels.iter().zip(&whole).filter(|(one, two)| one != two);
        assert_eq!(wrong.count(), 0, "after {told}");
        self.pictures[0] = (pixels, layers);
        self.pictures.swap(0, 1);
    }
}

#[test]
fn nothing_of_the_view_before_stays_on_the_screen() {
    let mut bench = small_library();
    bench.add("A/Ch 2.cbz", 4, (80, 260));
    bench.send(Message::Refresh);
    bench.settle();
    let mut screen = Screen::new(bench);
    let spine = Point::new(70.0, 220.0);
    for (told, key) in [
        ("a book", Named::ArrowRight),
        ("the next one", Named::ArrowRight),
        ("its actions", Named::F10),
        ("no actions", Named::Escape),
        ("the open book", Named::Enter),
        ("the next page", Named::Space),
        ("the keys", Named::F1),
        ("no keys", Named::Escape),
        ("the shelves", Named::Escape),
        ("one book back", Named::ArrowLeft),
    ] {
        screen.bench.key(key);
        screen.bench.settle();
        screen.go_on(told, None);
    }
    for (told, message) in [
        ("the search", Message::Search("Ch".into())),
        ("no search", Message::CloseSearch),
        ("Preferences", Message::TogglePreferences),
        ("the shelves again", Message::TogglePreferences),
    ] {
        screen.bench.send(message);
        screen.bench.settle();
        screen.go_on(told, None);
        screen.go_on("a pointer on a spine", Some(spine));
    }
}
