# Dragizy

Install Linux apps by dragging them onto a folder. Version 0.1 handles `.deb` files.

[![Dragizy](site/og.png)](https://dragizy.diantowa.com)

## Install

    curl -fsSL https://dragizy.diantowa.com/install | sh

It goes into `~/.local` and never asks for a password. You need x86-64, GTK 4.14,
libadwaita 1.5 and glibc 2.39 or newer. [Read the script](site/install) first if you like.

To remove it:

    curl -fsSL https://dragizy.diantowa.com/install | sh -s -- --remove

## Build

    cargo test
    cargo run -- ~/Downloads/some-app.deb

[CONTRIBUTING.md](CONTRIBUTING.md) has the setup, a map of the code and seven open jobs.
The first one needs no code: try a real app and report what happened.

## Decisions

- openSUSE first, but nothing that rules out Fedora and others.
- Look for a version made for the system first: distribution, vendor repository, then
  official and community OBS projects. Never offer `home:` projects by default.
- Otherwise install the file itself into `~/.local/opt`, without root and without running
  the package's scripts.
- `.rpm` goes through the system's package manager.
- Drivers, VPNs and system services only through a package made for the system.
- No AI in the first version. If it comes later: behind a button, through a CLI the user
  already has, and only choosing from fixed safe actions.

## Not done

Lookup in OBS, `.rpm`, AppImage, removing from the window, checking who made a file,
checking that an app really starts. Not tried with real packages yet.
