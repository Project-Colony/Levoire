//! What the shelves and the pages of a PDF show.

use super::*;
use crate::pdf::{LOCKED, Paper, deadly};
use iced::keyboard::{Key, Modifiers};

const PARTS: [&str; 5] = [
    "Avant de partir",
    "Le phare et ses gardiens",
    "Les relevés de la première année",
    "Ce que disent les marées",
    "Notes et remerciements",
];
const WORDS: [&str; 6] = [
    "Le phare a été allumé pour la première fois en 1874, un soir de brume. Le registre de cette nuit",
    "tient en trois lignes : l’heure, la hauteur de l’eau, et le nom du gardien. Les pages suivantes ne",
    "sont pas plus bavardes, mais elles sont toutes là, sans un seul jour d’absence, jusqu’à l’automne",
    "où la lampe fut remplacée. On y lit la patience de ceux qui comptent les choses sans savoir à qui",
    "ces nombres serviront. Les mesures étaient prises à la même heure, avec la même perche graduée, et",
    "notées au crayon, parce que l’encre gelait.",
];

/// The letters of a string of a PDF.
fn escaped(words: &str) -> String {
    let letters = words.chars().map(|letter| match letter {
        '(' | ')' | '\\' => format!("\\{letter}"),
        '’' => "\\222".into(),
        letter if letter.is_ascii() => letter.into(),
        letter => format!("\\{:03o}", u32::from(letter).min(255)),
    });
    letters.collect()
}

fn line(font: &str, size: u32, (x, y): (u32, u32), words: &str) -> String {
    format!(
        "BT /{font} {size} Tf {x} {y} Td ({}) Tj ET\n",
        escaped(words)
    )
}

/// A report of ten pages, two for each part, after a page with the contents.
fn report() -> Vec<u8> {
    let mut paper = Paper::default();
    // Each page comes after what it draws: the objects 9, 11, 13...
    let page_of_part = |part: usize| 9 + 2 * (1 + 2 * part);
    for (rank, name) in PARTS.iter().enumerate() {
        let next = if rank + 1 < PARTS.len() {
            format!("/Next {} 0 R", rank + 4)
        } else {
            String::new()
        };
        let page = page_of_part(rank);
        let name = escaped(name);
        paper.object(format!(
            "<< /Title ({name}) /Dest [{page} 0 R /XYZ 0 770 0] {next} >>"
        ));
    }
    let mut first = "0.13 0.27 0.42 rg 0 560 595 282 re f 1 g\n".to_string();
    first += &line("B", 30, (72, 690), "Les marées de l’île");
    first += &line("T", 15, (72, 655), "Cent ans de relevés au phare");
    first += "0 g\n";
    let mut links = String::new();
    for (rank, name) in PARTS.iter().enumerate() {
        let y = 480 - 34 * rank as u32;
        first += &line("T", 14, (72, y), name);
        first += &line("T", 14, (505, y), &(2 + 2 * rank).to_string());
        links += &format!(
            "<< /Subtype /Link /Rect [68 {} 527 {}] /Dest [{} 0 R /XYZ 0 770 0] >> ",
            y - 6,
            y + 14,
            page_of_part(rank)
        );
    }
    paper = paper.page((595, 842), &first, "", &format!("/Annots [{links}]"));
    for (rank, name) in PARTS.iter().enumerate() {
        for half in 0..2 {
            let mut page = String::new();
            let mut y = 740;
            if half == 0 {
                page += &line("B", 20, (72, y), &format!("{}. {name}", rank + 1));
                y -= 44;
            }
            for paragraph in 0..5 {
                for number in 0..WORDS.len() {
                    page += &line("T", 11, (72, y), WORDS[(number + paragraph * half) % 6]);
                    y -= 16;
                }
                y -= 12;
            }
            if half == 1 {
                for bar in 0..12 {
                    let height = 20 + (bar * 37 + rank as u32 * 11) % 60;
                    page += &format!("0.24 0.56 0.79 rg {} 90 26 {height} re f\n", 80 + bar * 36);
                }
                page += "0 g\n";
            }
            page += &line("T", 10, (292, 48), &(2 + 2 * rank + half).to_string());
            paper = paper.page((595, 842), &page, "", "");
        }
    }
    paper.root("/Outlines << /First 3 0 R >>").bytes()
}

fn slides() -> Vec<u8> {
    let slides = (0..6).fold(Paper::default(), |paper, number| {
        let mut slide =
            "0.96 0.93 0.86 rg 0 0 960 540 re f 0.77 0.44 0.35 rg 0 0 24 540 re f 0 g\n"
                .to_string();
        slide += &line("B", 44, (80, 400), PARTS[number % PARTS.len()]);
        slide += &line("F", 24, (80, 330), "Hauteur de l’eau, en mètres");
        paper.page((960, 540), &slide, "", "")
    });
    slides.bytes()
}

impl Bench {
    fn write_document(&self, name: &str, bytes: &[u8]) {
        let path = self.books().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    fn tap(&mut self, letter: &str) {
        self.press(Key::Character(letter.into()), Modifiers::empty());
        self.settle();
    }

    fn typed(&mut self, words: &str) {
        self.send(Message::Reading(reading::Message::Typed(words.into())));
        self.settle();
    }
}

#[test]
#[ignore = "draws pictures to look at, and compares nothing"]
fn pictures_of_documents() {
    let mut bench = Bench::new(DRAWING, true);
    stock(&mut bench);
    bench.write_document("Les marées.pdf", &report());
    bench.write_document("Présentation.pdf", &slides());
    bench.write_document("Contrat.pdf", LOCKED);
    bench.write_document("Piège.pdf", &deadly(6));
    bench.write_document("Une page.pdf", &deadly(1));
    for (rank, name) in [
        "Notice du four",
        "Plan du quai",
        "Guide des étoiles",
        "Thèse",
    ]
    .iter()
    .enumerate()
    {
        let mut paper = Paper::default();
        for _ in 0..(3 + rank * 60) {
            paper = paper.text(&[(60, 700, name.split(' ').next().unwrap())], "");
        }
        bench.write_document(&format!("Papiers/{name}.pdf"), &paper.bytes());
    }
    bench.send(Message::Refresh);
    bench.settle();
    bench.send(Message::DismissNotice);

    bench.open("Les marées.pdf");
    bench.late();
    bench.picture("300-document");
    let link = Point::new(420.0, 475.0);
    bench.hover(link);
    bench.picture_with("301-document-link", Some(link), &[]);
    bench.hover(Point::new(30.0, 280.0));
    bench.does(Action::GoTo(crate::reader::Position {
        page: 3,
        offset: 0.03,
    }));
    bench.late();
    bench.picture("302-document-text");
    bench.press(Key::Named(Named::Tab), Modifiers::empty());
    bench.settle();
    bench.picture("303-document-controls");
    bench.key(Named::Escape);
    bench.settle();
    bench.tap("c");
    bench.picture("304-document-contents");
    bench.key(Named::Escape);
    let edge = Point::new(1_150.0, 210.0);
    bench.hover(edge);
    bench.picture_with("305-document-thread", Some(edge), &[]);
    bench.hover(Point::new(30.0, 280.0));
    bench.command("f");
    bench.typed("la meme heure");
    bench.settle();
    bench.picture("306-document-find");
    bench.typed("zzz");
    bench.settle();
    bench.picture("307-document-not-found");
    bench.key(Named::Escape);
    bench.settle();
    for _ in 0..6 {
        bench.does(Action::Zoom(crate::reading::Zoom::In));
    }
    bench.late();
    bench.picture("308-document-zoom");
    bench.does(Action::Zoom(crate::reading::Zoom::Usual));
    bench.does(Action::ToggleMode);
    bench.does(Action::TogglePairs);
    bench.late();
    bench.picture("309-document-two-pages");
    bench.does(Action::TogglePairs);
    bench.does(Action::ToggleMode);
    let shorter = Paper::default().text(&[(72, 700, "Another version of the same file")], "");
    bench.write_document("Les marées.pdf", &shorter.bytes());
    std::thread::sleep(Duration::from_millis(900));
    bench.settle();
    bench.picture("310-document-new-version");
    bench.key(Named::Escape);
    bench.key(Named::Escape);
    bench.settle();

    bench.open("Présentation.pdf");
    bench.late();
    bench.picture("311-slides");
    bench.key(Named::Escape);
    bench.settle();
    bench.send(Message::DismissNotice);
    bench.picture("312-shelves-with-documents");
    bench.resize(Size::new(1_160.0, 900.0));
    bench.settle();
    bench.picture("313-shelves-with-documents-tall");
    bench.resize(DRAWING);

    bench.open("Contrat.pdf");
    bench.picture("320-password");
    bench.typed("wrong");
    bench.send(Message::Reading(reading::Message::Submit));
    bench.settle();
    bench.typed("secret");
    bench.picture("321-password-again");
    bench.key(Named::Escape);
    bench.settle();
    bench.open("Une page.pdf");
    bench.late();
    bench.picture("322-page-that-cannot-be-drawn");
    bench.key(Named::Escape);
    bench.settle();
    bench.open("Piège.pdf");
    bench.settle();
    bench.picture("323-file-left-alone");
    bench.key(Named::Escape);
    bench.settle();

    // Other windows and other colours.
    bench.write_document("Les marées.pdf", &report());
    bench.send(Message::Refresh);
    bench.settle();
    bench.theme("stellar_blade", "tachy");
    bench.open("Les marées.pdf");
    bench.command("f");
    bench.typed("heure");
    bench.late();
    bench.picture("330-document-dark");
    bench.key(Named::Escape);
    bench.settle();
    bench.resize(Size::new(420.0, 760.0));
    bench.settle();
    bench.tap("c");
    bench.picture("331-document-narrow-contents");
    bench.key(Named::Escape);
    bench.command("f");
    bench.typed("heure");
    bench.settle();
    bench.picture("332-document-narrow-find");
    bench.key(Named::Escape);
    bench.press(Key::Named(Named::Tab), Modifiers::empty());
    bench.settle();
    bench.picture("333-document-narrow-controls");
}
