<div align="center">

<img src="assets/icons/icon.png" alt="" width="128">

# Levoire

**Reader for comics, manhwa, novels and PDF files, with a library drawn as shelves.**

</div>

[![License: GPL-3.0-or-later](https://img.shields.io/badge/License-GPL--3.0--or--later-blue.svg)](LICENSE)
[![Colony app](https://img.shields.io/badge/Colony-Multimedia-purple)](https://github.com/Project-Colony/Colony)
[![Platforms](https://img.shields.io/badge/platforms-linux%20%7C%20windows%20%7C%20macOS-lightgrey)](#installation)

Levoire reads the comics, manhwa, novels and PDF files of the folders you choose. It
leaves them where they are. What you are reading faces you on the first shelf, with a
ribbon at your place. Under it, each series is a row of numbered spines, in a full
colour once read and a pale one before. An open book leaves nothing on the screen but
the page and a thin line for the progress.

![The shelves: three covers with a red ribbon at your place, rows of spines under them, then the last book open at the right](assets/screenshots/shelves.png)

> **Status:** the tests cover the library, the reading and the window. They run on Linux
> and Windows at each change, then on macOS once it is merged. On Linux the program has
> also been run whole in a small Wayland desktop made for that, with comics, a manhwa, a
> novel, a CB7 and PDF files. 78 PDF documents that come with Linux packages, 1,114
> pages in all, were drawn without losing a page. The files of the tests are small and
> made for them: if one of yours does not open, tell us in an
> [issue](https://github.com/Project-Colony/Levoire/issues). Not tried yet: a daily use
> on a real desktop, a touchpad, a window on Windows or macOS.

## What it does

- Finds your books in the folders you choose. A folder with several books becomes a
  series, in the order of the numbers. A new file shows up by itself.
- Shows one page at a time or one long strip for manhwa. It guesses which one from the
  pages. Your correction is kept for the series.
- Goes from a chapter to the next without a stop. A line between them says which one
  comes, or which one is not in the folder.
- Goes on by a screen with the space bar and stops between two drawings. Held down, the
  key glides. `A` scrolls by itself.
- Reads right to left, puts two pages side by side, cuts the margins, enlarges what is
  under the pointer.
- Skips an image that comes back in the chapters of a series, such as the notice of a
  team, once you said yes.
- Shows novels in a column of text in the colours of the theme, with the size, the font
  and the spacing you choose.
- Searches in novels and PDF files, opens their contents, follows their links.
- Shows the new version of a PDF as soon as LaTeX or Typst has written it, at the same
  line.
- Keeps your place to the line, or to the letter in a novel. The place follows a file
  that you rename, move, edit or pack in another format.
- Puts bookmarks on a line or on a sentence, with a short note.
- Copies its library once a day. When the file is damaged, the last good copy takes its
  place.
- Does everything with the keyboard. `F1` lists the keys.
- Has the Colony themes and accents, a text size, high contrast, a dyslexia-friendly
  font and reduced motion. It speaks English and French. Click the name in the corner to
  open Preferences.

![A page of a strip, with the controls that come when the pointer reaches an edge](assets/screenshots/strip.png)

![A page of a novel, with the names of its chapters beside the line](assets/screenshots/novel.png)

![A page of a PDF, with the places that a search found on the page and beside the line](assets/screenshots/document.png)

How each of these behaves, with all the limits, is in
[docs/reading.md](docs/reading.md).

## Formats

| Format | Where | Needs |
|---|---|---|
| CBZ, CBT, folders of pictures | Linux, Windows, macOS | nothing |
| CBR, CB7 | Linux, Windows, macOS | `bsdtar`, which Windows and macOS have. On Linux it is in `libarchive` (Arch), `libarchive-tools` (Debian, Ubuntu) or `bsdtar` (Fedora) |
| EPUB 2 and 3 without a lock | Linux, Windows, macOS | nothing |
| PDF | Linux | nothing |

## Commands

```bash
levoire              # the shelves
levoire FILE         # opens a book, in the window that is already there on Linux and macOS
levoire resume       # the last book, at your place
```

Preferences, General shows the line that gives `levoire resume` a key in Hyprland. A
switch there adds Levoire to the "Open with" list of the file manager.

## Installation

### Via Colony (recommended)

Install [Colony](https://github.com/Project-Colony/Colony), open the **Multimedia**
category and install Levoire. Colony checks the signature of the file before it
installs it. It offers the updates later.

### Direct binary download

Each file of the [latest release](https://github.com/Project-Colony/Levoire/releases/latest)
is the whole program. There is no installer.

| Platform | File |
|---|---|
| Linux (x86_64) | `levoire-linux` |
| Windows (x86_64) | `levoire-windows.exe` |
| macOS (Apple Silicon) | `levoire-macos` |
| macOS (Intel) | `levoire-macos-x86` |

- On Linux, run `chmod +x levoire-linux && ./levoire-linux`. It needs glibc 2.39 or
  newer, as in Ubuntu 24.04, Debian 13 and Fedora 40.
- On macOS, make the file executable and take the download mark off before you start
  it. On an Intel Mac, use `levoire-macos-x86`.

  ```bash
  chmod +x levoire-macos
  xattr -d com.apple.quarantine levoire-macos
  ./levoire-macos
  ```

- On Windows, start `levoire-windows.exe`. If SmartScreen shows "Windows protected your
  PC", click **More info**, then **Run anyway**.

The files have the signatures of Colony, described below. Apple and Microsoft have not
signed them, which is why macOS and Windows warn at the first start.

### Build from source

```bash
git clone https://github.com/Project-Colony/Levoire
cd Levoire
cargo build --release
```

Requires Rust 1.100 or newer. The binary is `target/release/levoire`
(`levoire.exe` on Windows).

On Linux you also need a C compiler (gcc or clang) but no development package:
Wayland, X11 and the graphics drivers are loaded when the program starts.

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

Every file of a release is signed by the Project Colony organisation in CI, never on a
developer machine. It comes with three more files:

| File | What it is |
|---|---|
| `<asset>.sig` | an ed25519 signature over the asset, made with the organisation's release key |
| `<asset>.meta` | three lines binding the asset to its file name, its sha256 and the release version |
| `<asset>.meta.sig` | an ed25519 signature over the `.meta` |

The private key is an organisation secret, used only by the shared
[sign-and-publish workflow](https://github.com/Project-Colony/Project-Colony-Resources/blob/main/.github/workflows/sign-and-publish.yml)
in a job that builds nothing; the jobs that compile Levoire never see it.
Colony checks all three files before it installs or updates Levoire. It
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

| Data | Stored or sent | Where and why |
|---|---|---|
| Your preferences | stored on this computer | `preferences/preferences.json` in the config folder, written when you change one and read at launch. It holds the paths of your library folders |
| Your library | stored on this computer | `library.db` in the data folder: the paths and titles of the books, the names and sizes of their pages, how far you read each one and when, your bookmarks and their notes, the 40 letters after your place in a novel and the sentence of each bookmark, small pictures of the covers you chose and of the images you skip. On Linux and macOS, only you can read it. The copies are in `backups/` next to it: 7 daily ones, one before each update of its format, 3 from before a copy was restored |
| A book you forget | deleted when Levoire closes | its line in the library, its bookmarks and its cover. With the last book of a series go the cover you chose for it and the images you skipped. The copies made before still have them |
| A PDF you open | in memory, while it is open | the whole file in the process that draws it, with the password if you typed one. A PDF with a password has no cover and no small pictures in the cache |
| A CBR or CB7 you open | on this computer, while it is open | its pages go to a file without a name in the cache folder, which the system deletes when the book or the program closes |
| The covers | stored on this computer | `covers/` in the cache folder: a small picture for each book, then one with all the pages of each of the last 200 chapters you read. Preferences, Library clears them |
| Log | stored on this computer | `levoire.log` in the data folder: the version, how many books each search found, then warnings and errors from the program and its graphics libraries. They can hold the paths of your folders and books, with the names of the pages inside. Each launch starts the file over |

| Platform | Config folder | Data folder | Cache folder |
|---|---|---|---|
| Linux | `~/.config/Colony/Levoire/` | `~/.local/share/Colony/Levoire/` | `~/.cache/Colony/Levoire/` |
| Windows | `%LOCALAPPDATA%\Colony\Levoire\` | the same | `cache\` inside it |
| macOS | `~/Library/Application Support/Colony/Levoire/` | the same | `~/Library/Caches/Colony/Levoire/` |

The switch for "Open with" writes `levoire.desktop` in the folder of your
applications (`~/.local/share/applications/`), with its icon in
`~/.local/share/icons/hicolor/`. It deletes both when it is off.

On Linux and macOS, a lock and a socket in the session's temporary folder let a
second launch hand its file to the first.

The About category of Preferences shows the paths. Delete the preferences file
to go back to the defaults.

This program will not transfer any information to other networked systems
unless specifically requested by the user or the person installing or operating
it.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
