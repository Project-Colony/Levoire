# Security Policy

Levoire is an empty base for now. It has no network code. It reads one file,
its own preferences, and writes that file and a log. A preferences file that
crashes it, hangs it or makes it write anywhere else is in scope.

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
