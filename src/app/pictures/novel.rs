//! What the shelves and the page of a novel show.

use super::*;
use crate::epub::tests::Epub;
use iced::keyboard::{Key, Modifiers};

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
    "« Vous allez à l’île ?",
    "– J’y suis née.",
    "– Alors vous savez qu’il n’y a plus de quai. On vous portera. »",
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
        <tr><td>1912</td><td>14</td><td>13</td></tr></table>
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

    fn command(&mut self, letter: &str) {
        self.press(Key::Character(letter.into()), Modifiers::COMMAND);
        self.settle();
    }

    fn does(&mut self, action: Action) {
        self.send(Message::Reading(reading::Message::Do(action)));
        self.settle();
    }

    fn late(&mut self) {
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
        "Un hiver",
        "Cendres",
        "Le Phare",
        "Minuit",
        "Racines",
        "Les Îles",
        "Le Vent",
        "Sable",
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
}
