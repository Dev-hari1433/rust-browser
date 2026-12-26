# Security

## Report a vulnerability

Please do not open a public issue. Use
[**Report a vulnerability**](https://github.com/Dev-hari1433/rust-browser/security/advisories/new)
on GitHub, which only the maintainers can read. Tell us what you did, what happened, the version from
Settings or `about:version`, and your Android version. A small page that shows the problem helps most.

## Versions

Only the newest release gets fixes. The project is a preview and has had no outside audit.

## What belongs here

- **Ours:** the app, the Rust core, the built-in extension, private tabs that leave traces, a way past
  HTTPS only, encrypted DNS that leaks, pages that reach what they should not.
- **Mozilla's:** faults in Gecko itself. Please
  [report those to Mozilla](https://www.mozilla.org/security/bug-bounty/). A monthly workflow proposes
  every new stable GeckoView here.
- **Not a security problem:** an ad that got through. That is an ordinary issue.

Every release lists the SHA-256 of its files. Previews carry a debug key, which proves nothing about who
made a file, so compare the sum.
