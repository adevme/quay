<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/header-dark.png">
    <img src="docs/header-light.png" width="238" alt="Quay">
  </picture>
</p>

<p align="center">A fast, light file manager for Linux and Windows.</p>

<p align="center"><img src="docs/screenshots/list.png" alt="List view"></p>

| Picture thumbnails | Video thumbnails | Properties |
| --- | --- | --- |
| ![](docs/screenshots/pictures.png) | ![](docs/screenshots/videos.png) | ![](docs/screenshots/properties.png) |

## Features

- Opens instantly and stays smooth in folders with hundreds of thousands of files
- List and icon views, Ctrl+scroll to zoom up to big thumbnails
- Quick Look: press Space to see a picture, video or text file big
- Picture and video thumbnails (reuses the system thumbnail cache on Linux)
- Several windows instead of tabs, with one shared clipboard
- Copy and move with a progress panel (speed, time left, several transfers at once), cancel, and a Replace / Keep Both / Skip prompt
- Drag files onto folders, the sidebar, the path bar or another Quay window; drop files in from other apps
- Drag a box to select
- Undo (Ctrl+Z) for rename, move, copy, trash and new folder
- Trash view with restore and empty
- Open With, Properties, Open Terminal Here
- Bookmarks, plus your existing GTK bookmarks on Linux
- Whole interface scaling from a config file

## Install

Build it:

    cargo build --release

Then add it to your app menu:

    ./target/release/quay --install

On Linux that puts the binary in `~/.local/bin`, the menu entry in `~/.local/share/applications` and the icons in `~/.local/share/icons`. To make it your default file manager:

    xdg-mime default quay.desktop inode/directory

On Windows it installs to `%LOCALAPPDATA%\Programs\quay`, adds a Start Menu entry and registers it in Apps & features. `--uninstall` removes everything again.

Building the Windows version from Linux:

    cargo build --release --target x86_64-pc-windows-gnu

## Keys

| Key | Action |
| --- | --- |
| Ctrl+N / Ctrl+W | New window / close window |
| Ctrl+L | Type a path |
| Ctrl+F | Filter |
| Ctrl+H | Show hidden files |
| Ctrl+1 / Ctrl+2 | List / icon view |
| Ctrl+scroll, Ctrl+= / Ctrl+- / Ctrl+0 | Zoom |
| Space | Quick Look: see the file big, arrows for the next one |
| Ctrl+C / Ctrl+X / Ctrl+V | Copy / cut / paste |
| Ctrl+Z | Undo |
| Ctrl+Shift+C | Copy path |
| Ctrl+Shift+N | New folder |
| F2 | Rename |
| Delete / Shift+Delete | Delete (to the Trash, Ctrl+Z brings it back) / erase straight away |
| Alt+Enter | Properties |
| Ctrl+D | Bookmark this folder |
| Ctrl+T | Terminal here |
| F5 | Reload |
| Backspace, Alt+Left / Alt+Right / Alt+Up | Back / forward / up |
| Middle-click a folder | Open it in a new window |
| Type a name | Jump to it |

While dragging, hold Ctrl to copy or Shift to move.

## Config

`~/.config/quay/config` on Linux, `%APPDATA%\quay\config` on Windows:

    scale = 1.2
    zoom = 1.0
    view = list
    hidden = false

`scale` sizes the whole interface (0.5 to 3.0). `zoom` is the starting file size (0.75 to 3.0). `view` is `list` or `grid`.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
