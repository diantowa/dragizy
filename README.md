# Dragizy

Install Linux apps the way a Mac does: open the file, drag the icon onto the folder, done.

[![Dragizy](site/og.png)](https://dragizy.diantowa.com)

You download a `.deb`, but your Linux isn't Debian. Dragizy opens it anyway, like an `.rpm` or
an AppImage, checks that it will work here, and puts it in your home folder. If the file can't work and your system has
its own version, you get that one instead. Every app it installed is in one window. To
remove one, drag it to the trash.

Dragizy is young. It is built and tried on openSUSE Leap 16.1 first.

## Install

    curl -fsSL https://dragizy.diantowa.com/install | sh

This downloads the finished program, so you need no Rust and no other language. It goes into
`~/.local` and doesn't ask for a password. [Read the script](site/install) first if you like.

You need x86-64. With GTK 4.14, libadwaita 1.5 and glibc 2.39 or newer you get the window.
Without them, as on a server, you get the same for the [terminal](#in-a-terminal).

To remove Dragizy, which leaves the apps you installed alone:

    curl -fsSL https://dragizy.diantowa.com/install | sh -s -- --remove

## Use

**Open Dragizy.** Press the Super (Windows) key, type "Dragizy" and press Enter. The first time,
it shows what it does and asks whether `.deb`, `.rpm` and AppImage files should open with it.
Say yes, and a double-click is enough from then on.

**Install an app.**

1. Download the `.deb`, `.rpm` or AppImage from the app's website. Which one doesn't matter.
2. Double-click it. Or open Dragizy and drop the file on its window, or press **+**.
3. Wait for the check. A list shows what it is doing.
4. Drag the app's icon onto the Applications folder. Enter and a double-click do the same.
5. Press **Open**. From now on the app is in your app menu, like any other.

If something is missing, Dragizy says what it can do about it. When your password is needed,
it is your system that asks for it.

**Open or remove an app.** Open Dragizy without a file to see everything you installed with it.
Press **Open**, or the trash icon to remove an app. Dragging an app onto the trash works too.
The app's own data and settings stay.

**Switch to another kind of file.** If you have an app from a `.deb` and open its AppImage, the
new one replaces it. Your settings stay. Dragizy says so before you drag. The file you
downloaded is copied, so you can delete it.

**Use a terminal program.** Programs such as ripgrep have no window. Dragizy shows the command
to type in a terminal.

**Update Dragizy.** When there is a new version, a row above your apps says so. Press
**Update**, then **Restart**.

### In a terminal

| Type | To |
| --- | --- |
| `dragizy install FILE` | Check a file, see what it is, and install it |
| `dragizy list` | See what you installed |
| `dragizy remove NAME` | Remove an app; its settings stay |
| `dragizy tui` | Do all of this on one screen |
| `dragizy update` | Get the newest Dragizy |
| `dragizy --history` | See every install and removal, and when |

`install` and `remove` ask first. In a script, add `--yes`. Without a desktop, `dragizy` alone
opens that one screen.

### If something doesn't work

| What you see | What to do |
| --- | --- |
| You have a `.tar.gz` or a `.zip` | Dragizy can't open those yet. Look for another file on the website |
| "… is for the whole system" | Drivers, VPNs and the like don't fit in a home folder. **Open with Your System** hands the file to your system's own software app |
| "… is made for a newer system" | Look on its website for a version for older systems, or an AppImage |
| Dragizy is not in the app menu | Run the install command again. If it was installed, log out and back in |
| App files open in another program | Right-click one, **Open With…**, choose Dragizy and turn on **Always use** |
| "zypper … is still open in a terminal" | Finish or close it there, then try again |
| The command of a terminal program is not found | Log out and back in, so `~/.local/bin` is looked in |
| An app installed but doesn't open | [Tell us](https://github.com/diantowa/dragizy/issues/new?template=app.yml) |

## What it does

| You open | What happens | Password |
| --- | --- | --- |
| An app | Installed in your home folder, with a menu entry | No |
| A terminal program | Installed in your home folder, the command works | No |
| An app that misses system libraries | Offers to add them, if your system has them | Yes |
| An app that can't work from a file, but your system has it | Installs your system's version | Yes |
| Anything else that can't work | Says why, before you can drag | |

When your file works and the system has the app too, one line under the drag lets you switch.

## Tried with real apps

On openSUSE Leap 16.1, in December 2026, with the files each maker publishes:

| File | App | Result |
| --- | --- | --- |
| `.deb` | Google Chrome, VS Code, Discord, Slack, Obsidian, Zoom | Installs and opens |
| `.deb` | ripgrep | Installs and runs in a terminal |
| `.deb` | LocalSend | Adds three missing libraries with one button, then installs and opens |
| `.deb` | Spotify | Misses the same three libraries; opens once they are there |
| `.deb` | Steam | Offers to add the 32-bit libraries it needs; not tried after that |
| `.rpm` | Google Chrome, Brave, VSCodium, Zoom | Installs and opens |
| `.rpm` | GitHub CLI | Installs and runs in a terminal |
| `.rpm` | LocalSend | Offers to add the one library it misses; not tried after that |
| AppImage | KeePassXC, LocalSend, Obsidian, Joplin | Installs and opens |
| AppImage | Neovim | Installs and runs in a terminal |

Does yours work? [Tell us](https://github.com/diantowa/dragizy/issues/new?template=app.yml).
That helps as much as code.

## What it does not do

- It doesn't check who made a file. Only install apps you trust.
- It updates itself when you say so, but not the apps that came from a file. Open the newer
  file to replace one.
- It doesn't add software repositories to your system.
- It doesn't install drivers, VPNs or servers from a file.
- It never runs the scripts inside a package.

## What comes next

Nothing is taken yet. Apps in a `.tar.gz` or `.zip`, pasted commands, other distributions and
news about app updates are all open: [pick a job](CONTRIBUTING.md#jobs).

## Work on it

    cargo test
    cargo run -- ~/Downloads/some-app.deb

- [CONTRIBUTING.md](CONTRIBUTING.md): set up, test safely, and pick a job
- [ARCHITECTURE.md](ARCHITECTURE.md): how it works, and why it works that way
- [CHANGELOG.md](CHANGELOG.md): what changed in each version
- [SECURITY.md](SECURITY.md): what it protects you from, and how to report a hole

MIT license.
