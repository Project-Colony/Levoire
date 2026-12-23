<div align="center">

# Levoire

**Reader for comics, manhwa, novels and PDF files, with a library drawn as shelves.**

</div>

[![License: GPL-3.0-or-later](https://img.shields.io/badge/License-GPL--3.0--or--later-blue.svg)](LICENSE)
[![Platforms](https://img.shields.io/badge/platforms-linux%20%7C%20windows%20%7C%20macOS-lightgrey)](#installation)

Levoire reads the CBZ, CBR, CB7, CBT, EPUB and PDF files of the folders you choose,
and folders of pictures, and leaves them where they are. PDF works on Linux only
for now. What you are reading faces
you on the first shelf, with a ribbon at your place. Under it, each series is a
row of numbered spines, in a full colour once read and a pale one before. An
open book leaves nothing on the screen but the page and a thin line for the
progress.

![The shelves: three covers with a red ribbon at your place, rows of spines under them, and the last book open at the right](assets/screenshots/shelves.png)

> **Status:** no version is released yet. The automatic tests cover the library,
> the reading and the window, and run on Linux and Windows. Nobody has used
> Levoire on a real desktop yet, and the code for macOS has only been
> type-checked. CBR, CB7 and EPUB were tried with small files made for the tests,
> not with those of a real library. PDF was tried with 78 documents that come with
> Linux packages, 1,114 pages in all.

## What it does

- A book is a CBZ, CBR, CB7 or CBT file, or a folder with at least 3 pictures in
  it. What a file is comes from its first bytes, so a RAR with the name of a CBZ
  opens too. CBR and CB7 need `bsdtar`, which Windows and macOS have; on Linux it
  is in the package `libarchive` (Arch), `libarchive-tools` (Debian, Ubuntu) or
  `bsdtar` (Fedora). A folder with several books is a series, in natural order
  (10 after 9). Right in the folder you choose, only books with the same title
  and another number go together. `ComicInfo.xml` gives the titles, the numbers
  and the direction. A new file shows up by itself.
- A shelf shows the state of your reading. The far chapters of a long series are
  bound into thick volumes, such as `1-60`. A click opens one, and its chapters
  stand on as many shelves as they need. A chapter that came after your last
  reading has a band of paper, a number that is absent leaves an empty place, and
  a file that is gone keeps its spine, in grey with a dashed outline, when you had
  opened it. A volume that holds some of these shows it too, and its card counts
  them.
- It shows one page at a time, or one long strip for manhwa. The mode is
  guessed from the pages of each book, and your correction is kept for the
  series, which is a folder. There is also right to left, zoom, full width and
  full screen.
- Chapters follow each other, up and down. Between two of them, a line says
  which one comes next, and which one is missing or damaged: "Chapter 14. 13 is
  not in the folder." A chapter is read once its last line was on the screen,
  however fast you went. Jumping to the end does not count, nor does a look at the
  end of a chapter from the start of the next one.
- The space bar goes on by a screen and stops between two drawings. When a
  drawing is taller than the window, two ticks show where the last screen ended.
  Shift and the space bar go back by the same steps. Held down, the key glides
  until you let go. `A` scrolls by itself, the wheel sets the speed, and the
  screen stays on meanwhile, on Linux desktops that have the
  `org.freedesktop.ScreenSaver` service.
- The thin line at the edge widens under the pointer into small pictures of the
  whole chapter, with your bookmarks and the names of its parts. Backspace and
  the back button of the mouse return to where you were before a jump, also in
  another chapter. When you scroll into a chapter you had already started, your
  place in it stays saved until you have read a screen there, and a button goes
  to it.
- Page by page, `T` puts two pages side by side in a wide window, with the cover
  and the double pages alone, and `P` shifts the pairs. `M` cuts the empty
  margins. `Z`, held down, shows what is under the pointer twice as large.
- An image that comes back in three chapters or more, such as the notice of a
  team, can be skipped in the whole series. Levoire asks once, at the end of a
  chapter, and leaves out images of one colour. The files do not change, and a
  line stays where the image was. This works for archives and not for folders of
  pictures, whose files are not read before you open them. Any page can become the
  cover of its series.
- Your place is saved 2 seconds after you stop, and when you leave. It follows a
  file that you rename, move, edit or pack in another format: the page is found by
  its contents. Two copies of one file are one book, with one place.
- The library is copied once a day, and 7 copies are kept. When its file is
  damaged, empty or gone, the last good copy takes its place and Levoire tells you
  when it was made. Preferences, Library saves a copy where you want, and restores
  one after showing what it holds.
- Novels are EPUB 2 or 3 files without a lock. The text scrolls in a column of
  about 70 letters, one chapter at a time, in the colours of the theme. The space
  bar starts the next screen with the first line that did not show whole. The
  size of the letters, the space between the lines, the width of the column, the
  alignment and the font are kept for all your novels. With the dyslexia-friendly
  font, only the left side is straight until you change it. The font is the first of
  these that your system has: Literata, Source Serif, Noto Serif, Liberation
  Serif, DejaVu Serif, Charter, Georgia, Times New Roman. Without any, or with
  `S`, it is the font of the window.
- Your place in a novel is a letter of the text, saved with the 40 letters that
  follow it. It stays there when the size of the window or of the letters
  changes, and Levoire looks for these letters in a corrected edition. A search,
  a link or the contents do not move it: it stays where you were reading until you
  have read a screen and a half at the other place. When you close the book before
  that, a button keeps the other place instead.
- A right click puts a bookmark on a sentence, which is tinted on the page. On a
  sentence that has one, it opens the note, with a button to remove the bookmark.
  Bookmarks follow their sentence in a corrected edition too. "Copy all" puts them
  on the clipboard as Markdown.
- `Ctrl+F` searches in the novel, without accents or capitals, and `F3` goes to
  the next place. The line at the edge is the whole novel there, with a mark for
  each chapter and each place found. `C` writes the names of the chapters beside
  it. A note opens over the page. Notes written in the middle of the text go to
  the end of their chapter. A link to a web page is only shown, with a button to
  copy it.
- On the shelves, each novel has its own colour and height, and is as thick as it
  is long. Novels in one folder stand together under its name. Those that name the
  same series in their description, or have the same title with another number, are
  a series. An EPUB with nothing but pictures opens as a comic.
- A PDF is read page by page or as one long strip, in the same view as a comic. It
  starts as a strip, or page by page when most of its pages are wider than long, as
  slides are. Each page is drawn again at every zoom, so it stays sharp. `C` opens the
  table of contents, whose chapters are also marks on the line at the edge.
- `Ctrl+F` searches in a PDF too, and gives the places as it finds them. A word cut at
  the end of a line is found whole. When the pages are scans without words, Levoire
  says so.
- With the pointer on a link inside the PDF, the place it goes to shows in a small
  window. `N` goes from link to link, and Enter follows one. As in a novel, a link, a
  search or the contents leave your place where you were reading.
- When the open PDF is written again, by LaTeX or Typst for example, the new version
  takes its place once the file has not changed for half a second. You stay at the
  same line of the same page, and the old pages show until then.
- A PDF with a password asks for it each time. Levoire does not write the password,
  nor any picture of the pages, on the disk.
- Each PDF has a spine of its own, under the name of its folder. Those with the same
  name and another number are a series.
- "Read without a trace" opens a book and writes nothing about it.
- A bookmark marks the exact line and can have a short note.
- Everything can be done without a mouse. `F1` lists the keys.
- The name in the corner opens Preferences: the Colony themes and accents,
  text size, high contrast, a dyslexia-friendly font, reduced motion, English or
  French.

![A page of a strip, with the controls that come when the pointer reaches an edge](assets/screenshots/strip.png)

![A page of a novel, with the names of its chapters beside the line](assets/screenshots/novel.png)

![A page of a PDF, with the places that a search found on the page and beside the line](assets/screenshots/document.png)

A damaged page shows a message in its place and the others can still be read. When
an archive is cut or broken, Levoire reads the pages it finds, says that the rest
is missing, and does not count the book as read by itself.
Files are read with limits: 8 GB and 20,000 entries for an archive, 4 GB once a
CBR or a CB7 is unpacked, 200 MB and 100 million pixels for a page. The text of a
novel can have 20 MB and 200,000 paragraphs for a chapter, 64 MB in all, and take
256 MB of memory. An archive with a password, or a novel locked by its shop, is
not opened.

A PDF can have 2 GB and 20,000 pages. Another process draws it. This process gets the
open file and nothing else. The system gives it 2 GB of memory besides the size of the
file, and Levoire gives it 20 seconds for a page. A page that takes more shows a message,
and the others can still be read. After 3 such ends in a minute, Levoire leaves the file
alone, and does not open it again by itself until the file changes. Windows and macOS
have no such limit in Levoire yet, which is why PDF is not read there. Forms cannot be
filled in, and Levoire never writes in a PDF.

From the style sheets of a novel, Levoire takes what is bold, in
italics, centred, raised or hidden. A table is written row by row, and SVG
drawings are replaced by their description. The text of a novel or a PDF cannot be
selected, because iced 0.14 has no way to do it.

`levoire resume` opens the last book at your place, also when it is not in one of
your folders. On Linux, Preferences, General shows the line that gives this
command a key in Hyprland, and has a switch that adds Levoire to the "Open with"
list of the file manager.

`levoire FILE` opens a book, in the window that is already open if there is one
(on Windows, each launch has its own window). Wayland does not let that window
come to the front by itself: it asks for attention, and your compositor decides
what to do. Hyprland marks it as urgent, and goes to it when its option
`misc:focus_on_activate` is on. Files cannot be dropped on the
window under Wayland, because iced 0.14 does not support it. Screen readers do
not work with iced 0.14 either.

## Installation

There is nothing to install yet, neither in
[Colony](https://github.com/Project-Colony/Colony) nor on the releases page.

### Build from source

```bash
git clone https://github.com/Project-Colony/Levoire
cd Levoire
cargo build --release
```

Requires Rust 1.100 or newer. The binary is `target/release/levoire`
(`levoire.exe` on Windows).

On Linux you also need a C compiler (gcc or clang), and no development package:
Wayland, X11 and the graphics drivers are loaded when the program starts. Levoire
draws with Vulkan, Metal or DirectX 12, and with the processor when there is none
of them: it does not use OpenGL, on which iced 0.14 leaves out the words of the
spines.

Before you open a pull request, run what CI runs:

```bash
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

The window can be looked at without opening it. This test draws every screen
into PNG files:

```bash
LEVOIRE_PICTURES=/some/folder cargo test -- --ignored pictures
```

The rest is in the
[contributing guide](https://github.com/Project-Colony/.github/blob/main/CONTRIBUTING.md)
that every Project Colony repository shares.

## Code signing policy

No release exists yet. When one does, every asset on its page is signed by the
Project Colony organisation in CI, never on a developer machine, and comes with
three more files:

| File | What it is |
|---|---|
| `<asset>.sig` | an ed25519 signature over the asset, made with the organisation's release key |
| `<asset>.meta` | three lines binding the asset to its file name, its sha256 and the release version |
| `<asset>.meta.sig` | an ed25519 signature over the `.meta` |

The private key is an organisation secret, used only by the shared
[sign-and-publish workflow](https://github.com/Project-Colony/Project-Colony-Resources/blob/main/.github/workflows/sign-and-publish.yml)
in a job that builds nothing; the jobs that compile Levoire never see it.
Colony checks all three files before it installs or updates Levoire, and
refuses a release older than the one installed. To check a download yourself
with OpenSSL 3 (the same commands work for every asset):

```bash
cat > colony-release.pub <<'EOF'
-----BEGIN PUBLIC KEY-----
MCowBQYDK2VwAyEARNjg3Nn8H6/aBg1unwGjkUTcrdTxERNefVaqU8cFu0s=
-----END PUBLIC KEY-----
EOF
a=levoire-linux
openssl pkeyutl -verify -pubin -inkey colony-release.pub -rawin -in "$a" -sigfile "$a.sig"
openssl pkeyutl -verify -pubin -inkey colony-release.pub -rawin -in "$a.meta" -sigfile "$a.meta.sig"
cat "$a.meta"     # version=<tag>, asset=<file name>, sha256=<digest>
sha256sum "$a"    # the digest must equal the sha256 line
```

How releases are built, signed and published:
[design/releases.md](https://github.com/Project-Colony/Project-Colony-Resources/blob/main/design/releases.md#5-signing).

## Privacy

Levoire sends no telemetry, no analytics and no crash reports. It has no
network code and connects to no server.

| Data | Stored or sent | Where, and why |
|---|---|---|
| Your preferences | stored on this computer | `preferences/preferences.json` in the config folder, written when you change one and read at launch. It holds the paths of your library folders |
| Your library | stored on this computer | `library.db` in the data folder: the paths and titles of the books, the names and sizes of their pages, how far you read each one and when, your bookmarks and their notes, the 40 letters after your place in a novel and the sentence of each bookmark, small pictures of the covers you chose and of the images you skip. On Linux and macOS, only you can read it. The copies are in `backups/` next to it: 7 daily ones, one before each update of its format, and 3 from before a copy was restored |
| A book you forget | deleted when Levoire closes | its line in the library, its bookmarks and its cover. With the last book of a series go the cover you chose for it and the images you skipped. The copies made before still have them |
| A PDF you open | in memory, while it is open | the whole file, in the process that draws it, and the password if you typed one. A PDF with a password has no cover and no small pictures in the cache |
| A CBR or CB7 you open | on this computer, while it is open | its pages go to a file without a name in the cache folder, which the system deletes when the book or the program closes |
| The covers | stored on this computer | `covers/` in the cache folder: a small picture for each book, and one with all the pages of each of the last 200 chapters you read. Preferences, Library clears them |
| Log | stored on this computer | `levoire.log` in the data folder: the version, how many books each search found, then warnings and errors from the program and its graphics libraries. They can hold the paths of your folders and books, and the names of the pages inside. Each launch starts the file over |

| Platform | Config folder | Data folder | Cache folder |
|---|---|---|---|
| Linux | `~/.config/Colony/Levoire/` | `~/.local/share/Colony/Levoire/` | `~/.cache/Colony/Levoire/` |
| Windows | `%LOCALAPPDATA%\Colony\Levoire\` | the same | `cache\` inside it |
| macOS | `~/Library/Application Support/Colony/Levoire/` | the same | `~/Library/Caches/Colony/Levoire/` |

The switch for "Open with" writes `levoire.desktop` in the folder of your
applications (`~/.local/share/applications/`), and deletes it when it is off.

On Linux and macOS, a lock and a socket in the session's temporary folder let a
second launch hand its file to the first.

The About category of Preferences shows the paths. Delete the preferences file
to go back to the defaults.

This program will not transfer any information to other networked systems
unless specifically requested by the user or the person installing or operating
it.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
