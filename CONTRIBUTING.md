# Help build Dragizy

Dragizy makes installing an app on Linux feel like this: open the file, drag the icon onto
the folder, done. Version 0.1 does that for `.deb` apps. Most of the rest is open.

Say on an issue what you want to take, so two people don't do the same thing. Small pull
requests are easiest to review.

## Getting started

You need Rust and the development files of GTK 4.14 and libadwaita 1.5 or newer
(`gtk4-devel libadwaita-devel` on openSUSE).

    cargo test
    cargo run -- ~/Downloads/some-app.deb

| File | What is in it |
| --- | --- |
| `src/lib.rs` | Opening, checking, installing and removing a package. No window code. |
| `src/archive.rs` | Reading a `.deb` |
| `src/entry.rs` | Reading and rewriting menu entries |
| `src/main.rs` | The window |
| `src/stage.rs` | The animation after the drop |
| `site/` | The website and the `curl` installer |

To look at a slow install, run a debug build with `DRAGIZY_SLOW=2000`.

## Jobs

### Try a real package

No code. Drop in a `.deb` of an app you use and open an issue with: the app and where the
file came from, your distribution and version, whether it installed, whether it opened, and
the message if it didn't. Use an app you can do without for a day.

### Find the native version

Before installing the file itself, look for the same app made for this system: the
distribution, the vendor's own repository, then official and community projects in the
openSUSE Build Service. Personal `home:` projects are never offered by default, because
adding one lets its owner install software as root. `opi` shows how the search works.

### Paste a command

Read `sudo zypper install vlc`, `dnf install` or `apt install`, take out the package name
and find it for this system. Never run the text. Adding a repository needs a clear question
first; `curl … | sh` is refused with an explanation.

### RPM files

Hand them to the system's package manager (PackageKit over D-Bus), with its own password
prompt, and show its real progress. `Package::install_with` shows how progress is reported.

### AppImage

Read the name and icon, move the file into place, make it executable and add a menu entry.

### Applications window

What Dragizy shows when it is opened without a file: a grid of installed apps. Click to
open, drag a file in to install, drag an app to the trash to remove it. `remove()` exists.

### Fedora, Ubuntu

Run it on your distribution, fix what breaks, and write down what it needs.

## What stays

- Scripts inside a package are never run.
- Installing a file into the home folder never needs root.
- Every refusal says why, in words someone new to Linux understands.
- Nothing is sent anywhere without the user pressing something that says so.
- New behavior comes with a test. Tests never touch the real home folder.
