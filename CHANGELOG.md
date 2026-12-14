# Changes

## 0.3.1

- If you deleted an app's folder by hand, you can install that app again. Its dead menu entry
  goes away by itself the next time you open Dragizy.

## 0.3.0

New:

- `.rpm` files install like a `.deb`: in your home folder, without a password, and without
  running their scripts. One that was made for another distribution works if your system has
  the libraries it needs.
- AppImages get a place, an icon and a menu entry. The name and the icon are read without
  starting the app, and the file you downloaded stays where it is.
- Dragizy works in a terminal: `dragizy install FILE`, `dragizy list`, `dragizy remove NAME` and
  `dragizy update`. `dragizy tui` is all of it on one screen.
- There is a second version without a window, for servers and older systems. The install
  command picks the right one.
- An app from another kind of file replaces the one you have. It says so first, and your
  settings stay.
- Drivers, VPNs and the like can be handed to your system's own software app with one button.
- It now notices an app that is made for a newer system than yours, before you install it.

The first time you open it, it asks once more which files it may open, because there are more of
them now.

## 0.2.0

New:

- Opening Dragizy without a file shows every app it installed. Open one from there, or
  remove it: press the trash icon, or drag the app onto the trash that comes up.
- Terminal programs can be installed too. They are in the same list.
- If an app misses libraries that your system has, one button adds them.
- If a file can't work but your system has the app, you can install that one instead.
- While it works, a bar shows how far it is and a short list shows each step: what is being
  unpacked, downloaded and installed.
- Big packages are checked on all processor cores: VS Code
  went from 21 to 4 seconds on 14 cores.
- It tells you when there is a newer Dragizy, and updates itself when you press Update.
- The first start shows what Dragizy does, and asks whether `.deb` files should open with it.
- Your first app shows how to drag it. Other help comes up when you need it: an `.rpm`,
  AppImage, Windows or Mac file now says what it is and what to look for instead.
- If something else is using the package manager, such as a `zypper update` that still waits
  for an answer, Dragizy says what it is, before it asks for your password.
- A new icon.
- `dragizy --history` shows what was installed and removed, and when.
- "Report This App" fills in a report on GitHub. You see it before it is sent.

Fixed, found with ten real apps:

- Discord, Spotify and LocalSend were not recognized as apps.
- Missing libraries were only found for the program itself, not for its plugins.
- Steam installed but could not start without 32-bit libraries. It now says so first.
- Chrome had no icon.

Apps installed with 0.1 keep working. Install them again to see them in the list.

## 0.1.0

First version: drag a `.deb` onto the folder to install it in your home folder.
