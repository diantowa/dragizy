# How Dragizy works

Read this once and you should know where to make your change. Function names are given so you
can search for them.

## The idea

A `.deb` is an archive: the app's files, a description, and scripts that Debian would run as
root. Dragizy uses the first two and never the scripts. So the whole job is:

1. unpack the file next to where apps live
2. work out what the app is, and whether it can work here
3. on the drop, rename the unpacked folder into place and add a menu entry

Steps 1 and 2 happen while the window opens. That is why letting go feels instant.

## The path of a file

```
            file.deb
               │
     Package::open_with          unpack into ~/.local/opt/.new.XXXX/root
               │                 find the menu entry, icon and program
               │                 look for problems
               │
        System::app              does the system have this app too?
        System::has_parts        does it have the missing libraries?
               │
        Ui::show_opened          picks one of these:
               │
   ┌───────────┼────────────────┬───────────────────┐
 works     parts missing    can't work,         can't work,
   │       system has them  system has the app  nothing else
   │           │                │                   │
 drag      "Install the      drag installs       says why,
 the file  Missing Parts"    the system's        offers to
   │       then starts over  version             report it
   │                            │
Package::install_with     System::install_app
   └─────────────┬──────────────┘
           App::save             now it is in the Applications window
```

The file always comes first, because it is what the user chose. The system's version is the
fallback, or a small button when both work.

## The code

The library (`src/lib.rs` and the modules it names) does the work and knows nothing about the
window. The program (`src/main.rs`, `list.rs`, `stage.rs`) is the window and decides nothing
about packages. Keep it that way: it is what makes the work testable.

| File | What is in it |
| --- | --- |
| `src/lib.rs` | `Package`: open, check, install. `remove`. `Dirs`: where everything goes. |
| `src/archive.rs` | Unpacks a `.deb`, and follows links without leaving the package. |
| `src/entry.rs` | Finds, reads and rewrites menu entries (`.desktop` files). |
| `src/system.rs` | `System`: the only file that talks to zypper, rpm and pkexec. |
| `src/apps.rs` | `App`: the list of what was installed, from a file or from the system. |
| `src/history.rs` | One line of text per install and removal. |
| `src/update.rs` | Looks for a newer Dragizy and installs it. |
| `src/main.rs` | The window: which page shows, and what each button does. |
| `src/list.rs` | The Applications page with its trash. |
| `src/welcome.rs` | The page at the first start, with the question about `.deb` files. |
| `src/demo.rs` | The animation on that page: an app glides into the folder. |
| `src/stage.rs` | The animation after the drop: folder, bar, check mark. |
| `tests/install.rs` | Builds small `.deb` files and installs them in a scratch folder. |
| `examples/` | `check` and `install`: the same work without a window. |
| `site/` | The website and the `curl` installer. Plain files, no build step. |

Slow work runs in `gio::spawn_blocking`; its result comes back to the window in
`glib::spawn_future_local`. `Ui` counts loads, so a slow check can't replace a newer one.

## What it writes

| Place | What |
| --- | --- |
| `~/.local/opt/<package>/` | The app, as it was in the package |
| `~/.local/opt/<package>/.files` | Every file outside that folder that belongs to it |
| `~/.local/opt/<package>/.version` | The installed version |
| `~/.local/opt/.new.XXXX/` | A package being looked at. Deleted when the window closes |
| `~/.local/bin/<command>` | A link to the program |
| `~/.local/share/applications/`, `icons/`, `mime/` | Menu entry, icons, file types |
| `~/.local/share/dragizy/apps/` | One small text file per app in the list |
| `~/.local/share/dragizy/history.tsv` | When, what, name, version, from. `dragizy --history` shows it |

`Dirs::for_user` uses `XDG_DATA_HOME` in place of `~/.local/share` when it is set.

`.files` is what makes removing exact. It is written before the files it names, so an install
that is cut off can still be removed. A file that exists and isn't in the list belongs to
something else, and the install stops rather than replace it.

`~/.local/share/dragizy/latest` holds the newest version of Dragizy; its date says when that was
last asked.

`~/.local/share/dragizy/welcomed` is empty and means the welcome page was seen. Delete it to see
the page again.

There is no database. Everything can be read with a text editor, and deleting the `dragizy`
folder loses only the list and the history.

## Finding out what the app is

Real packages are less tidy than the Debian rules suggest. Each rule below is there because
of an app that needed it.

**The menu entry** (`Entry::find`) is in `usr/share/applications`. It may be a link to
elsewhere in the package (Discord). If that folder has none, any `.desktop` file in the
package counts (Spotify keeps it with the app and lets a script copy it).

**The program** is what the entry's `Exec` names, in the usual folders. If it isn't there, the
only executable in the package with that name (LocalSend links to it from a script). With two
candidates it would be a guess, so there is none.

**The icon** (`find_icon`) has the name the entry gives, then an image in an `icons` folder
with a similar name (Spotify), then an image called `logo` (Chrome).

**No menu entry at all** means a terminal program, if there is something in `usr/bin`
(ripgrep). If there isn't, it is not an app.

## Finding out whether it works here

Nothing is run to find out. These checks read files:

| Check | Refuses |
| --- | --- |
| Architecture | Apps for another kind of computer |
| `check_services` | Packages with system services, drivers or kernel modules |
| `check_32_bit` | Steam and others that need 32-bit libraries |
| `check_program` | Programs with a place under `/usr` built in, and programs that can't run |
| `missing_libraries` | Programs whose libraries are neither here nor in the package |

`missing_libraries` also looks through the libraries the package brings, because an app often
needs something only through one of its plugins. It can't see what an app loads by itself
later. Passing these checks means "nothing known is wrong", not "this works".

A `Problem` has a text for the user and, if the system could solve it, the `parts` to ask for,
such as `libXss.so.1()(64bit)`. Packages name their libraries in that form, so it works
without a table of names for each distribution.

## Using the system's packages

`src/system.rs` runs the same tools a person would:

- Searching: `zypper search` without refreshing. Needs no password and takes about a second.
- Installing: `pkexec zypper install`, so the system itself asks for the password. With
  `--no-force-resolution` it stops instead of removing something else to make room.
- Removing: `pkexec rpm -e`, after `rpm -e --test`. `zypper remove` would also remove whatever
  depends on the app; rpm refuses, and Dragizy then says what needs it.

`read_step` turns the lines zypper prints into the steps on screen. If zypper changes its
wording, installing still works and only the steps stay away.

Only one program at a time can change packages. `busy` reads `/run/zypp.pid` to say which one
is in the way, before anyone types a password for nothing.

Dragizy itself never runs as root and never sees the password. A search term that starts with
`-` or contains a wildcard is dropped, and `--` ends the options.

### Adding another package manager

Everything outside `system.rs` only uses these, so a second one needs the same answers:

| Function | Answers |
| --- | --- |
| `detect` | Is this package manager here? |
| `app` | Which package is this app, and is it installed? |
| `has_parts` | Can it supply these libraries? |
| `install_app`, `install_parts` | Install, and report how far along it is |
| `has`, `menu_entry` | Is it still there, and what opens it? |
| `remove_app` | Remove only this, or say what needs it |

dnf is closest: it knows the same library names. apt doesn't, and needs another way to get
from a library to a package. Turn `System` into a trait when the second one exists, not before.

## Updating Dragizy itself

When a window opens, `update::available` asks GitHub where `releases/latest` leads, at most once
a day. Offline, it stays quiet. A newer version shows as a row above the list of apps, not
while an app is being installed.

`update::install` runs `site/install`, which is built into the program. One script for the
first install and for updates means one thing to test. It checks the download, starts the new
version once, and then replaces the old one in a single step, so a failed update leaves the old
version working. Restart closes the windows and starts the new one after running work is done.

This only happens for a Dragizy in `~/.local/bin`. A distribution updates its own.

## Why it is like this

- **The home folder, not `/opt`.** No password, and nothing it does can break the system.
- **No scripts from packages.** They expect Debian and root. It costs some apps, which are
  refused with a reason.
- **No Flatpak.** Dragizy is for the app as its maker published it, or as your system has it.
- **No repositories added for you.** Whoever runs a repository can install anything as root on
  the next update. If this comes, it will be a short list of app makers with checked keys.
  Personal projects (`home:` in OBS, COPR, PPA) will not be offered.
- **No database of working apps in the program.** Reports go to GitHub, where people can read
  and correct them.
- **No AI.** If it ever comes: behind a button, and only choosing from fixed, safe actions.
