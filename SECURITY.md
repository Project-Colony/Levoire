# Security Policy

Levoire opens files that come from anywhere, so a CBZ made to harm it is the
main thing to look at. It has no network code.

What it reads:

- CBZ archives, the `ComicInfo.xml` inside, and PNG, JPEG, WebP and GIF pages.
  The limits are 8 GB and 20,000 entries for an archive, 16 MB for its index,
  1 MB for `ComicInfo.xml`, 200 MB and 100 million pixels for a page. Nothing is
  extracted to the disk, and names inside an archive are never used as paths.
- The names of the files in the folders you chose, links followed.
- Its own files: preferences, library database and its daily copies, covers.
- On Linux and macOS, a socket in the folder of the session
  (`$XDG_RUNTIME_DIR` on Linux), where a second launch sends the path of a file
  to open.

What it writes: those files of its own and a log. It never changes a book.

In scope: a file that makes Levoire run code, crash, hang, go far over its
limits, or write anywhere else. So is a local program of another user that
reaches the socket. A program that already runs as you can read and change the
library, and Levoire does not protect it from that.

## Supported versions

There is no release yet: report against the `main` branch. Once releases
exist, only the **latest release** receives security fixes. The fix for a
vulnerability is the next release, not a patch to an older one.

## Reporting a vulnerability

Please report vulnerabilities **privately** via
[GitHub Security Advisories](https://github.com/Project-Colony/Levoire/security/advisories/new)
("Report a vulnerability"). Do not open a public issue for exploitable bugs.

Include the version (`levoire --version`) or the commit, the platform, and the
steps or the file that reproduce it. The report stays private until a fix is
out.
