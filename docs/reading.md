# How Levoire behaves

The README says what Levoire does. This page has the details: how books are
recognised, how your place is kept, what the limits are.

## Books and shelves

A book is a CBZ, CBR, CB7, CBT, EPUB or PDF file, or a folder with at least 3
pictures in it. What a file is comes from its first bytes, so a RAR with the name of
a CBZ opens too.

A folder with several books is a series, in natural order (10 after 9). Right in the
folder you choose, only books with the same title and another number go together.
`ComicInfo.xml` gives the titles, the numbers and the direction. A new file shows up
by itself.

The far chapters of a long series are bound into thick volumes, such as `1-60`. A
click opens one. Its chapters stand on as many shelves as they need. A chapter that
came after your last reading has a band of paper. A number that is absent leaves an
empty place. A file that is gone keeps its spine, in grey with a dashed outline, when
you had opened it. A volume that holds some of these shows it too. Its card counts
them.

Each novel has its own colour and height. It is as thick as it is long. Novels in one
folder stand together under its name. Those that name the same series in their
description, or have the same title with another number, are a series. Each PDF has a
spine of its own, under the name of its folder. Those with the same name and another
number are a series.

"Read without a trace" opens a book and writes nothing about it.

## Comics and manhwa

The mode, one page at a time or one long strip, is guessed from the pages of each
book. Your correction is kept for the series, which is a folder.

Between two chapters, a line says which one comes next. It also says which one is
missing or damaged: "Chapter 14. 13 is not in the folder." A chapter is read once its
last line was on the screen, however fast you went. Jumping to the end does not
count. A look at the end of a chapter from the start of the next one does not count
either. When you scroll into a chapter you had already started, your place in it
stays saved until you have read a screen there. A button goes to it.

The space bar goes on by a screen and stops between two drawings. When a drawing is
taller than the window, two ticks show where the last screen ended. Shift and the
space bar go back by the same steps. Held down, the key glides until you let go. `A`
scrolls by itself. The wheel sets the speed. The screen stays on meanwhile, on Linux
desktops that have the `org.freedesktop.ScreenSaver` service.

Page by page, `T` puts two pages side by side in a wide window, with the cover and
the double pages alone. `P` shifts the pairs. `M` cuts the empty margins. `Z`, held
down, shows what is under the pointer twice as large.

An image that comes back in three chapters or more, such as the notice of a team, can
be skipped in the whole series. Levoire asks once, at the end of a chapter. It leaves
out images of one colour. The files do not change. A line stays where the image was.
This works for archives. The files of a folder of pictures are not read before you
open them, so nothing is found there. Any page can become the cover of its series.

A damaged page shows a message in its place. The others can still be read. When an
archive is cut or broken, Levoire reads the pages it finds, says that the rest is
missing and does not count the book as read by itself.

## Novels

Novels are EPUB 2 or 3 files without a lock. The text scrolls in a column of about 70
letters, one chapter at a time, in the colours of the theme. The space bar starts the
next screen with the first line that did not show whole.

The size of the letters, the space between the lines, the width of the column, the
alignment and the font are kept for all your novels. With the dyslexia-friendly font,
only the left side is straight until you change it. The font is the first of these
that your system has: Literata, Source Serif, Noto Serif, Liberation Serif, DejaVu
Serif, Charter, Georgia, Times New Roman. Without any, or with `S`, it is the font of
the window.

`Ctrl+F` searches without accents or capitals. `F3` goes to the next place. The line
at the edge is the whole novel there, with a mark for each chapter and each place
found. `C` writes the names of the chapters beside it. A note opens over the page.
Notes written in the middle of the text go to the end of their chapter. A link to a
web page is only shown, with a button to copy it.

A right click puts a bookmark on a sentence, which is tinted on the page. On a
sentence that has one, it opens the note, with a button to remove the bookmark.
"Copy all" puts the bookmarks on the clipboard as Markdown.

From the style sheets of a novel, Levoire takes what is bold, in italics, centred,
raised or hidden. A table is written row by row. SVG drawings are replaced by their
description. An EPUB with nothing but pictures opens as a comic.

## PDF files, on Linux

A PDF starts as a strip, or page by page when most of its pages are wider than long,
as slides are. Each page is drawn again at every zoom, so it stays sharp. `C` opens
the table of contents, whose chapters are also marks on the line at the edge.

`Ctrl+F` gives the places as it finds them. A word cut at the end of a line is found
whole. When the pages are scans without words, Levoire says so.

With the pointer on a link inside the PDF, the place it goes to shows in a small
window. `N` goes from link to link. Enter follows one.

When the open PDF is written again, by LaTeX or Typst for example, the new version
takes its place once the file has not changed for half a second. You stay at the same
line of the same page. The old pages show until then.

A PDF with a password asks for it each time. Levoire writes neither the password nor
any picture of the pages on the disk.

Another process draws the pages. It gets the open file and nothing else. The system
gives it 2 GB of memory besides the size of the file. Levoire gives it 20 seconds for
a page. A page that takes more shows a message. After 3 such ends in a minute,
Levoire leaves the file alone and does not open it again by itself until the file
changes. Windows and macOS have no such limit in Levoire yet, which is why PDF is
read on Linux for now. Levoire never writes in a PDF, so forms cannot be filled in.

## Your place

Your place is saved 2 seconds after you stop and when you leave. It follows a file
that you rename, move, edit or pack in another format: the page is found by its
contents. Two copies of one file are one book, with one place.

In a novel, your place is a letter of the text, saved with the 40 letters that follow
it. It stays there when the size of the window or of the letters changes. Levoire
looks for these letters in a corrected edition. Bookmarks follow their sentence in
the same way.

A search, a link or the contents of a novel or a PDF do not move your place. It stays
where you were reading until you have read a screen and a half at the other place.
When you close the book before that, a button keeps the other place instead.

The thin line at the edge widens under the pointer into small pictures of the whole
chapter, with your bookmarks and the names of its parts. Backspace and the back
button of the mouse return to where you were before a jump, also in another chapter.

## The library file

The library is copied once a day. 7 copies are kept. When its file is damaged, empty
or gone, the last good copy takes its place and Levoire tells you when it was made.
Preferences, Library saves a copy where you want. It also restores one, after showing
what it holds.

## Limits

| What | Limit |
|---|---|
| An archive | 8 GB and 20,000 files, or 4 GB once a CBR or a CB7 is unpacked |
| A page of a comic | 200 MB and 100 million pixels |
| A novel | 20 MB and 200,000 paragraphs for a chapter, 64 MB of text in all, 256 MB of memory |
| A PDF | 2 GB and 20,000 pages |

- An archive with a password, or a novel locked by its shop, is not opened.
- The text of a novel or a PDF cannot be selected: iced 0.14 has no way to do it.
- Files cannot be dropped on the window under Wayland, which iced 0.14 does not
  support there. Screen readers do not work with iced 0.14 either.
- Levoire draws with Vulkan, Metal or DirectX 12. When there is none of them, the
  processor draws. OpenGL is left out, because iced 0.14 does not write the words of
  the spines with it.

## Opening Levoire from elsewhere

`levoire FILE` opens a book, in the window that is already open if there is one. On
Windows, each launch has its own window. Wayland does not let that window come to the
front by itself: it asks for attention. Your compositor decides what to do. Hyprland
marks it as urgent, then goes to it when its option `misc:focus_on_activate` is on.

`levoire resume` opens the last book at your place, also when it is not in one of your
folders. On Linux, Preferences, General shows the line that gives this command a key
in Hyprland. A switch there adds Levoire to the "Open with" list of the file manager.
