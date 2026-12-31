//! What the shelves and the page of a novel show.

use super::*;
use crate::epub::tests::Epub;
use iced::keyboard::{Key, Modifiers};
use iced::mouse;

const TITLES: [&str; 9] = [
    "La lettre",
    "Le phare",
    "Ce que disait Anselme",
    "Marée basse",
    "La chambre du nord",
    "Un hiver sans bateaux",
    "Le registre",
    "La dernière traversée",
    "Le retour",
];

const PARAGRAPHS: [&str; 9] = [
    "La lettre arriva un mardi, avec trois semaines de retard et une enveloppe gonflée par l’eau de mer. \
     Irène la posa contre la cafetière, le temps de finir le pain, puis l’ouvrit avec le couteau.",
    "« Le phare s’éteindra au printemps, disait-elle. Si vous voulez voir la maison avant qu’on la ferme, \
     venez maintenant. » Il n’y avait pas de signature, seulement un dessin au crayon : une fenêtre, et derrière elle, \
     la mer.",
    "Elle prit le bateau de sept heures.",
    "Sur le pont, un homme en ciré jaune comptait des caisses de citrons. Il s’arrêta à quarante-deux, la regarda, \
     et recommença depuis le début sans rien dire.",
    "« Vous allez à l’île ? »",
    "« J’y suis née. »",
    "« Alors vous savez qu’il n’y a plus de quai. On vous portera. »",
    "Le vent tourna vers midi. L’île apparut d’abord comme une erreur dans la ligne de l’horizon, puis comme un dos \
     de bête endormie, et enfin comme ce qu’elle était : quatre maisons, un phare, et beaucoup de ciel autour.",
    "On la porta, en effet. Anselme l’attendait sur les rochers, plus petit que dans ses souvenirs, avec le même \
     bonnet et la même façon de ne pas demander si le voyage avait été bon.",
];

fn chapter(number: usize) -> String {
    let mut body = format!("<h2>{}</h2>", TITLES[number]);
    for turn in 0..4 {
        for (rank, words) in PARAGRAPHS.iter().enumerate() {
            let rank = (rank + number) % PARAGRAPHS.len();
            let words = if turn == 0 { PARAGRAPHS[rank] } else { words };
            let note = if turn == 0 && rank == 3 {
                "<a epub:type='noteref' href='notes.xhtml#n1'>1</a>"
            } else {
                ""
            };
            body += &format!("<p>{words}{note}</p>");
        }
        body += ["<p>* * *</p>", "<hr/>", "<p>&nbsp;</p>", ""][turn];
    }
    body
}

fn novel(title: &str, author: &str, colour: usize) -> Epub {
    let mut book = Epub::new(title)
        .author(author)
        .file(
            "cover.jpg",
            "cover-image",
            cover(colour, colour as f32 / 7.0),
        )
        .chapter("", "<div><img src='cover.jpg' alt='Couverture'/></div>");
    for (number, title) in TITLES.iter().enumerate() {
        book = book.chapter(title, &chapter(number));
    }
    book.document(
        "notes.xhtml",
        "Notes",
        "<h2>Notes</h2><aside id='n1'><p>Les citrons venaient du continent. On en mettait dans le thé, \
         contre le mal de mer, et sur les rebords des fenêtres, contre le mauvais œil. \
         <a href='c2.xhtml'>↩</a></p></aside>",
    )
}

/// A chapter with all that a page can have.
fn mixed() -> String {
    format!(
        "<h1>Le registre</h1><p>{}</p>
        <h3>Ce qu’il y avait dans la malle</h3>
        <ul><li>un carnet à la couverture <b>verte</b>, presque vide</li><li>trois clés, dont une <i>très</i> petite</li>
        <li>une carte de l’île, dessinée à la main</li></ul>
        <ol start='9'><li>le neuvième bateau</li><li>le dixième, qui n’est jamais revenu, malgré les feux allumés \
        toute la nuit sur la pointe et les cloches de la chapelle</li></ol>
        <blockquote><p>La mer rend ce qu’on lui prête, disait la première page, mais jamais le jour convenu.</p></blockquote>
        <p style='text-align:center'>Fin de la première page</p>
        <figure><img src='map.png' alt='La carte de l’île'/></figure>
        <table><tr><th>Année</th><th>Bateaux</th><th>Retours</th></tr><tr><td>1911</td><td>12</td><td>12</td></tr>
        <tr><td><p>1912</p></td><td><p>14</p></td><td><p>13<sup>2</sup></p></td></tr></table>
        <p>Il était écrit 1<sup>er</sup> mars<a epub:type='noteref' href='#mars'>3</a>, et H<sub>2</sub>O sous un dessin.</p>
        <aside epub:type='footnote' id='mars'><p>Le jour où la pompe gela.</p></aside>
        <pre>47° 12′ N\n03° 02′ O</pre>
        <p>{}</p><p>Le texte était signé <a href='https://example.org/anselme'>Anselme</a>, <ruby>島<rt>しま</rt></ruby>, 섬.</p>",
        PARAGRAPHS[7], PARAGRAPHS[8]
    )
}

impl Bench {
    fn write_novel(&self, name: &str, book: Epub) {
        let path = self.books().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        book.zip().save(&path);
    }

    pub(super) fn command(&mut self, letter: &str) {
        self.press(Key::Character(letter.into()), Modifiers::COMMAND);
        self.settle();
    }

    pub(super) fn does(&mut self, action: Action) {
        self.send(Message::Reading(reading::Message::Do(action)));
        self.settle();
    }

    pub(super) fn late(&mut self) {
        self.send(Message::Tick(Instant::now() + Duration::from_secs(12)));
        self.settle();
    }
}

#[test]
#[ignore = "draws pictures to look at, and compares nothing"]
fn pictures_of_novels() {
    let mut bench = Bench::new(DRAWING, true);
    stock(&mut bench);
    let shelf = [
        "Roman",
        "La Mer",
        "Vingt mille lieues sous les mers",
        "Un hiver sans bateaux",
        "Le Phare du bout du monde",
        "Les Travailleurs de la mer",
        "Racines",
        "Voyage au centre de la Terre",
        "Le Vent",
        "Le Tour du monde en quatre-vingts jours",
        "Octobre",
        "Nord",
    ];
    for (rank, title) in shelf.iter().enumerate() {
        // The first ones are long, and some have no cover.
        let mut book = if rank % 3 == 1 {
            Epub::new(title).author("Ada")
        } else {
            novel(title, "Ada", rank)
        };
        for _ in 0..(rank * 7) % 40 {
            book = book.chapter("", &chapter(1));
        }
        bench.write_novel(
            &format!("Romans/{title}.epub"),
            book.chapter("Un", &chapter(0)),
        );
    }
    let map = panels(1);
    let registry = novel("Le Registre", "Ada", 5)
        .file("map.png", "", map)
        .document("mixed.xhtml", "Le registre (suite)", &mixed());
    bench.write_novel("Le Registre.epub", registry);
    for number in 1..=3 {
        let series = format!(
            "<meta name='calibre:series' content='Les Traversées'/>\
             <meta name='calibre:series_index' content='{number}'/>"
        );
        let book = novel(&format!("Traversée {number}"), "B. Autre", 3).metadata(&series);
        bench.write_novel(&format!("B. Autre/{number}/livre {number}.epub"), book);
        // One without covers.
        let bare = Epub::new(&format!("Les Marées {number}")).chapter("Un", &chapter(0));
        bench.write_novel(&format!("Marées/Les Marées {number}.epub"), bare);
    }
    bench.send(Message::Refresh);
    bench.settle();
    bench.send(Message::DismissNotice);

    bench.open("Roman.epub");
    bench.late();
    bench.picture("200-cover");
    bench.does(Action::Chapter(true));
    bench.late();
    bench.picture("201-novel");
    bench.key(Named::Space);
    bench.settle();
    bench.picture("202-novel-second-screen");
    bench.press(Key::Named(Named::Tab), Modifiers::empty());
    bench.settle();
    bench.picture("203-novel-controls");
    bench.key(Named::Escape);
    bench.settle();
    let edge = Point::new(1_150.0, 210.0);
    bench.hover(edge);
    bench.picture_with("204-novel-thread", Some(edge), &[]);
    bench.hover(Point::new(500.0, 300.0));
    bench.press(Key::Character("c".into()), Modifiers::empty());
    bench.key(Named::ArrowDown);
    bench.key(Named::ArrowDown);
    bench.settle();
    bench.picture("205-novel-contents");
    bench.key(Named::Enter);
    bench.settle();
    bench.late();
    bench.picture("206-novel-chapter");
    bench.command("f");
    for letters in ["i", "il", "ile"] {
        bench.send(Message::Reading(reading::Message::Typed(letters.into())));
    }
    bench.settle();
    bench.picture("207-novel-find");
    bench.key(Named::Escape);
    bench.key(Named::Home);
    bench.does(Action::Chapter(true));
    bench.press(Key::Character("n".into()), Modifiers::empty());
    bench.settle();
    bench.late();
    bench.picture("208-novel-link");
    bench.key(Named::Enter);
    bench.settle();
    bench.picture("209-novel-note");
    bench.key(Named::Escape);
    bench.command("d");
    bench.send(Message::Reading(reading::Message::Typed("Le début".into())));
    bench.picture("210-novel-bookmark");
    bench.send(Message::Reading(reading::Message::Submit));
    bench.does(Action::Chapter(true));
    bench.command("d");
    bench.send(Message::Reading(reading::Message::Submit));
    bench.settle();
    bench.press(Key::Character("b".into()), Modifiers::empty());
    bench.settle();
    bench.picture("211-novel-bookmarks");
    bench.key(Named::Escape);
    let right = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right));
    for (name, y) in [
        ("214-novel-right-click", 250.0),
        ("215-novel-marked", 420.0),
    ] {
        bench.point(Point::new(560.0, y), [right.clone()]);
        bench.settle();
        bench.picture(name);
    }
    bench.send(Message::Reading(reading::Message::Submit));
    bench.point(Point::new(560.0, 250.0), [right]);
    bench.settle();
    bench.picture("216-novel-old-bookmark");
    bench.key(Named::Escape);
    bench.settle();
    bench.picture("217-novel-tint");
    bench.key(Named::End);
    bench.settle();
    bench.late();
    bench.picture("212-novel-end");
    bench.key(Named::Space);
    bench.settle();
    bench.picture("213-novel-offer");
    bench.key(Named::Escape);
    bench.key(Named::Escape);
    bench.settle();
    bench.send(Message::DismissNotice);
    bench.picture("220-shelves-with-novels");
    bench.resize(Size::new(1_160.0, 900.0));
    bench.settle();
    bench.picture("221-shelves-with-novels-tall");
    bench.resize(DRAWING);

    bench.open("Le Registre.epub");
    bench.key(Named::End);
    bench.settle();
    bench.late();
    bench.picture("230-mixed-end");
    bench.does(Action::GoTo(crate::reader::Position {
        page: 11,
        offset: 0.0,
    }));
    bench.late();
    bench.picture("231-mixed");
    bench.key(Named::Space);
    bench.settle();
    bench.late();
    bench.picture("232-mixed-second");
    bench.key(Named::Space);
    bench.settle();
    bench.late();
    bench.picture("233-mixed-third");
    pictures_of_every_look(&mut bench);
}

/// The same pages with other colours, letters and windows.
fn pictures_of_every_look(bench: &mut Bench) {
    bench.does(Action::Start);
    bench.does(Action::Chapter(true));
    bench.does(Action::Chapter(true));
    bench.key(Named::Space);
    bench.settle();
    bench.late();
    let shows_bars = |bench: &mut Bench, name: &str| {
        bench.press(Key::Named(Named::Tab), Modifiers::empty());
        bench.settle();
        bench.picture(name);
        bench.key(Named::Escape);
        bench.settle();
    };
    bench.theme("stellar_blade", "kaya");
    shows_bars(bench, "240-dark-kaya");
    bench.theme("stellar_blade", "lily");
    bench.press(Key::Character("c".into()), Modifiers::empty());
    bench.picture("241-dark-lily-contents");
    bench.key(Named::Escape);
    bench.preference(Change::HighContrast(true));
    shows_bars(bench, "242-dark-high-contrast");
    bench.theme("stellar_blade", "enya");
    shows_bars(bench, "243-light-high-contrast");
    bench.preference(Change::HighContrast(false));
    bench.theme("parchment", "light");
    bench.picture("244-light-parchment");
    bench.theme("stellar_blade", "enya");
    bench.preference(Change::DyslexiaFont(true));
    bench.picture("245-dyslexia");
    bench.preference(Change::DyslexiaFont(false));
    for (name, font, text) in [
        ("246-text-072", FontSize::Small, TextSize::Small),
        ("247-text-168", FontSize::Large, TextSize::XLarge),
    ] {
        bench.preference(Change::FontSize(font));
        bench.preference(Change::TextSize(text));
        shows_bars(bench, name);
    }
    bench.preference(Change::FontSize(FontSize::Default));
    bench.preference(Change::TextSize(TextSize::Default));
    bench.does(Action::Novel(crate::reading::NovelChange::Serif));
    bench.does(Action::Novel(crate::reading::NovelChange::Justified));
    bench.late();
    bench.picture("248-font-of-the-window");
    bench.does(Action::Novel(crate::reading::NovelChange::Serif));
    bench.does(Action::Novel(crate::reading::NovelChange::Justified));
    for (name, size) in [
        ("250-novel-420x760", (420.0, 760.0)),
        ("251-novel-240x300", (240.0, 300.0)),
        ("252-novel-3440x1440", (3_440.0, 1_440.0)),
        ("253-novel-1920x1080", (1_920.0, 1_080.0)),
    ] {
        bench.resize(size.into());
        bench.settle();
        bench.late();
        shows_bars(bench, name);
        bench.command("f");
        bench.send(Message::Reading(reading::Message::Typed("anselme".into())));
        bench.settle();
        bench.picture(&format!("{name}-find"));
        bench.key(Named::Escape);
        bench.settle();
    }
    bench.resize(DRAWING);
    bench.settle();
    bench.key(Named::Escape);
    bench.settle();
    bench.send(Message::DismissNotice);
    bench.picture("260-novel-beside");
    let id = bench.book_id("Le Registre.epub");
    let shelf = shelves::Shelf::Novels(PathBuf::new());
    bench.send(Message::Shelves(shelves::Message::Menu(Spot {
        shelf,
        book: id,
    })));
    bench.settle();
    bench.picture("261-sheet-of-a-novel");
    bench.key(Named::Escape);
    let romans = bench.books().join("Romans");
    let shelf = shelves::Shelf::Novels(romans);
    bench.send(Message::Shelves(shelves::Message::Press(Target::Name(
        shelf,
    ))));
    bench.settle();
    bench.key(Named::ArrowRight);
    bench.key(Named::ArrowRight);
    bench.settle();
    bench.picture("262-shelf-of-novels");
    bench.send(Message::AllShelves);
    bench.press(Key::Named(Named::F1), Modifiers::empty());
    bench.settle();
    bench.send(Message::ScrollPreferences(560.0));
    bench.settle();
    bench.picture("263-shortcuts");
}

/// What the shelves say when a novel is closed on another place than its own.
#[test]
#[ignore = "draws pictures to look at, and compares nothing"]
fn pictures_after_a_look() {
    let mut bench = Bench::new(DRAWING, true);
    bench.write_novel("Le Registre.epub", novel("Le Registre", "Ada", 5));
    bench.send(Message::Refresh);
    bench.settle();
    bench.open("Le Registre.epub");
    for _ in 0..4 {
        bench.key(Named::Space);
        bench.settle();
    }
    bench.key(Named::End);
    bench.key(Named::Escape);
    bench.settle();
    bench.picture("234-shelves-after-a-look");
    bench.resize(Size::new(420.0, 760.0));
    bench.settle();
    bench.picture("235-shelves-after-a-look-420x760");
    bench.resize(DRAWING);
    bench.send(Message::Undo);
    bench.settle();
    bench.picture("236-shelves-with-the-other-place");
}
