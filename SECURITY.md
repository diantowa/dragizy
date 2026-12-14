# Security

## Reporting a hole

Please don't open a public issue. Use
[Report a vulnerability](https://github.com/diantowa/dragizy/security/advisories/new), which
only the maintainer can read. Say what you did and what happened; a file that shows it helps
most. Only the newest version gets fixes.

## What Dragizy protects you from

- Scripts inside a package are never run. An AppImage isn't started to find out what it is.
- Dragizy doesn't run as root. When something needs a password, your system asks for it and
  Dragizy never sees it.
- Files from a package can't land outside its own folder, except menu entries, icons and file
  types, and those never replace something that isn't the app's.
- It makes one connection by itself: at most once a day, when you open it, it asks GitHub for
  the number of the newest version. It sends nothing about you or your apps. GitHub sees your
  IP address, as with any page you visit. This can't be turned off.
- A report opens in your browser, and you send it yourself.

## What it does not protect you from

**The app itself.** Once you open it, an app can do whatever you can do. Dragizy doesn't check
who made a file and doesn't lock apps in. Only install apps you trust, from the maker's site.

Some sandboxes that an app brings need root to set up. From your home folder, apps such as
Chrome use the kernel's own sandbox instead.

## Updates of Dragizy

Dragizy updates itself only when you press Update. It downloads the release from GitHub over
HTTPS, checks that it arrived whole, and tries it before it replaces the old version.

That check finds damage, not bad intent: whoever controls the GitHub account could publish a
bad version. So releases are built by GitHub from the public code, and a published file or
version tag can't be changed afterwards.

## Checking a release

Releases from 0.2.0 on are built on GitHub from the public code, which signs where each one
came from:

    gh attestation verify dragizy-v0.3.1-linux-x86_64.tar.gz --repo diantowa/dragizy
