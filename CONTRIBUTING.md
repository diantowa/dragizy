# Help build Dragizy

You don't need to write code to help, and you don't need to know packaging to write code here.

Say on an issue what you want to take, so two people don't do the same thing. Small pull
requests are easiest to review.

## Getting started

You need a recent stable Rust and the development files of GTK 4.14 and libadwaita 1.5 or
newer:

| System | Packages |
| --- | --- |
| openSUSE | `gtk4-devel libadwaita-devel` |
| Fedora | `gtk4-devel libadwaita-devel` |
| Debian, Ubuntu | `libgtk-4-dev libadwaita-1-dev` |

Then:

    cargo test
    cargo run -- ~/Downloads/some-app.deb

This runs Dragizy from the build folder, so it doesn't show up in your app menu. To put your
own build there, as people will get it:

    ./release.sh
    DRAGIZY_VERSION=v$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml) DRAGIZY_FROM=$PWD/dist sh site/install

[ARCHITECTURE.md](ARCHITECTURE.md) explains how it works and where things are.

## Testing without touching your own apps

`cargo test` only uses scratch folders. `cargo run` installs for real, in your home folder.
To keep it apart, give it another home. Set both of these; with only `HOME` changed, the list
and the menu entries still go to your own folder:

    mkdir -p /tmp/home
    HOME=/tmp/home XDG_DATA_HOME=/tmp/home/.local/share target/debug/dragizy some-app.deb

Without a window:

    cargo run --example check -- *.deb

That says what Dragizy makes of each file: the name, what is missing, and whether the system
has it. It installs nothing. It is the fastest way to work on recognizing apps.

To look at a slow install, set `DRAGIZY_SLOW=2000` with a debug build.

Buttons that ask for a password change your real system, in any home folder.

## Before you open a pull request

    cargo fmt
    cargo clippy --all-targets
    cargo test

The same three run on GitHub. New behavior comes with a test. If an app taught you something,
put the shape of its package in `tests/install.rs` and the reason in ARCHITECTURE.md.

## Jobs

### Try a real package

No code. Open a `.deb` of an app you use and
[report what happened](https://github.com/diantowa/dragizy/issues/new?template=app.yml), also
when it just worked. Use an app you can do without for a day.

### Paste a command

Read `sudo zypper install vlc`, `dnf install` or `apt install`, take out the package name
and find it for this system with `System::app`. Never run the text. `curl … | sh` is refused
with an explanation.

### RPM files

Being built for 0.3 by diantowa; ask in an issue before you start on it. They go into the home
folder like a `.deb`, without a password and without running their scripts. The libraries a
program needs decide whether it works here, not the distribution it was made for.

### AppImage

Being built for 0.3 by diantowa; ask in an issue before you start on it. The file stays whole.
Its name and icon are read without running it, then it gets a place and a menu entry.

### Terminal

Being built for 0.3 by diantowa; ask in an issue before you start on it. `install`, `list` and
`remove` as commands, and a small screen with the same steps as the window. It also has to run
where there is no GTK. People get it finished, like the window: no Rust or other language
needed to install it.

### Fedora, Ubuntu

Installing from a file should already work. Run it, fix what breaks, and write down what it
needs. The system's own packages need a second `System`:
[what that takes](ARCHITECTURE.md#adding-another-package-manager).

### App updates

Dragizy updates itself, but can't tell you that a newer version of an app is out. The plan: only for apps whose maker
publishes a signed list of versions, and always asking first. Start with an issue about how
to check the signature, because that is the hard part.

### Other languages

The texts are still changing. From 0.3 on they will be ready to translate. Until then, an
issue that says which text confused you is worth more.

## What stays

- Scripts inside a package are never run.
- Installing a file into the home folder never needs root.
- Every refusal says why, in words someone new to Linux understands.
- Nothing about the user or their apps is sent without them pressing something that says so.
- Tests never touch the real home folder.

## Making a release

For whoever looks after the project:

1. Set the version in `Cargo.toml`, run `cargo build`, and add it to CHANGELOG.md.
2. Commit, then `git tag v0.2.0 && git push origin main v0.2.0`.
3. GitHub builds it, tests it, signs where it was built, and publishes the release.

Everyone who has Dragizy is offered the new version within a day, so try it first, as in
[Getting started](#getting-started).

Dragizy updates itself with the copy of `site/install` it was built with. Keep its settings
and the names of the release files as they are, or older versions can't update.

The third number is for fixes. The second goes up when there is something new and it holds.
