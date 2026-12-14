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

    rustup target add x86_64-unknown-linux-musl
    ./release.sh
    DRAGIZY_VERSION=v$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml) DRAGIZY_FROM=$PWD/dist sh site/install

The second half of `release.sh` builds the version for the terminal as one file that needs
nothing else. For that you also need a C compiler for musl (`musl-tools` on Ubuntu,
`musl-gcc` on Fedora).

[ARCHITECTURE.md](ARCHITECTURE.md) explains how it works and where things are.

## Testing without touching your own apps

`cargo test` only uses scratch folders. `cargo run` installs for real, in your home folder.
To keep it apart, give it another home. Set both of these; with only `HOME` changed, the list
and the menu entries still go to your own folder:

    mkdir -p /tmp/home
    HOME=/tmp/home XDG_DATA_HOME=/tmp/home/.local/share target/debug/dragizy some-app.deb

Without a window:

    cargo run --example check -- *.deb *.rpm *.AppImage

That says what Dragizy makes of each file: the name, what is missing, and whether the system
has it. It installs nothing. It is the fastest way to work on recognizing apps.

To look at a slow install, set `DRAGIZY_SLOW=2000` with a debug build.

Buttons that ask for a password change your real system, in any home folder.

## Before you open a pull request

    cargo fmt
    cargo clippy --all-targets
    cargo clippy --all-targets --no-default-features
    cargo test

The same four run on GitHub. The third is the version without a window. New behavior comes with a test. If an app taught you something,
put the shape of its package in `tests/install.rs` and the reason in ARCHITECTURE.md.

## Jobs

### Try a real package

No code. Open the `.deb`, `.rpm` or AppImage of an app you use and
[report what happened](https://github.com/diantowa/dragizy/issues/new?template=app.yml), also
when it just worked. Use an app you can do without for a day.

### Paste a command

Read `sudo zypper install vlc`, `dnf install` or `apt install`, take out the package name
and find it for this system with `System::app`. Never run the text. `curl … | sh` is refused
with an explanation.

### Compressed folders

Some apps come as a `.tar.gz`, `.tar.xz` or `.zip`: a folder with the program in it and no menu
entry. Unpacking is the easy part; `src/archive.rs` already reads these. The work is finding the
program, its name and its icon without running anything, and telling an app from source code.
When it isn't clear, say so instead of guessing. Start with the real files of five apps.

### Fedora, Ubuntu

Installing from a file should already work. Run it, fix what breaks, and write down what it
needs. The system's own packages need a second `System`:
[what that takes](ARCHITECTURE.md#adding-another-package-manager).

### App updates

Dragizy updates itself, but can't tell you that a newer version of an app is out. The plan: only for apps whose maker
publishes a signed list of versions, and always asking first. Start with an issue about how
to check the signature, because that is the hard part.

### Other languages

The texts are still changing, so translating has to wait a little. Until then, an issue that
says which text confused you is worth more.

## What stays

- Scripts inside a package are never run.
- Installing a file into the home folder never needs root.
- Every refusal says why, in words someone new to Linux understands.
- Nothing about the user or their apps is sent without them pressing something that says so.
- Tests never touch the real home folder.

## Making a release

For whoever looks after the project:

1. Set the version in `Cargo.toml`, run `cargo build`, and add it to CHANGELOG.md.
2. Commit, then `git tag v0.3.0 && git push origin main v0.3.0`.
3. GitHub builds it, tests it, signs where it was built, and publishes the release.

Everyone who has Dragizy is offered the new version within a day, so try it first, as in
[Getting started](#getting-started).

Dragizy updates itself with the copy of `site/install` it was built with. Keep its settings
and the names of the release files as they are, or older versions can't update.

The third number is for fixes. The second goes up when there is something new and it holds.
