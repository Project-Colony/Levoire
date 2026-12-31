# Security Policy

Levoire opens files that come from anywhere, so a book made to harm it is the main
thing to look at. It has no network code.

What it reads:

- Archives (CBZ, CBT, EPUB), read inside the program: `ComicInfo.xml`, the documents
  and style sheets of an EPUB, PNG, JPEG, WebP and GIF pages. The limits are 8 GB and
  20,000 entries for an archive, 16 MB for its index, 1 MB for `ComicInfo.xml`, 200 MB
  and 100 million pixels for a page. Names inside an archive are never used as paths.
- CBR and CB7 files, unpacked by the `bsdtar` of the system. Levoire looks at the first
  bytes of the file before that. The pages go to a file without a name in the cache
  folder, 4 GB at most.
- PDF files, on Linux only, in a process of their own that gets the open file. It has
  2 GB of memory besides the size of the file and 20 seconds for a page.
- The names of the files in the folders you chose, links followed.
- Its own files: preferences, library database and its daily copies, covers.
- On Linux and macOS, a socket in the folder of the session (`$XDG_RUNTIME_DIR` on
  Linux), where a second launch sends the path of a file to open.

What it writes: those files of its own, a log and, when you ask for it, a copy of the
library or an entry in the "Open with" list. It never changes a book.

In scope: a file that makes Levoire run code, crash, hang, go far over its limits or
write anywhere else. So is a local program of another user that reaches the socket. A
program that already runs as you can read and change the library. Levoire does not
protect it from that.

## Supported versions

There is no release yet: report against the `main` branch. Once releases
exist, only the **latest release** receives security fixes. The fix for a
vulnerability is the next release, not a patch to an older one.

## Reporting a vulnerability

Please report vulnerabilities **privately** via
[GitHub Security Advisories](https://github.com/Project-Colony/Levoire/security/advisories/new)
("Report a vulnerability"). Do not open a public issue for exploitable bugs.

Include the version (`levoire --version`) or the commit, the platform and the
steps or the file that reproduce it. The report stays private until a fix is
out.
