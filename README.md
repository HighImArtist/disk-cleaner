# Disk Cleaner

Shows what fills a drive as rings, and moves what you tick to the trash. A free, open source alternative to WinDirStat and DaisyDisk for Linux, Windows and macOS, in Rust with [egui](https://github.com/emilk/egui).

**Download:** [Windows](https://github.com/HighImArtist/disk-cleaner/releases/latest/download/disk-cleaner-windows-x86_64.exe) · [Linux](https://github.com/HighImArtist/disk-cleaner/releases/latest/download/disk-cleaner-linux-x86_64.tar.gz) · [macOS](https://github.com/HighImArtist/disk-cleaner/releases/latest/download/disk-cleaner-macos.zip) · [how to start it on each system](https://github.com/HighImArtist/disk-cleaner/releases/latest)

The files are not signed, so Windows and macOS warn the first time. The release page says what to click and has the checksums.

- **Safe to delete** lists only caches that a program makes again by itself, and checks each one on the disk right before it goes.
- **Everything goes to the trash** (the Recycle Bin on Windows), so you can undo it. Only "Empty" deletes for good, and it asks first.
- **System folders, other accounts and your main folders can't be thrown away**, and neither can something a program has open.

<p align="center"><img src="docs/hero.webp" alt="Disk Cleaner" width="100%"></p>

<table>
  <tr>
    <td width="50%" align="center"><a href="docs/folders.webp"><img src="docs/folders.webp" alt="Every folder by size"></a><br><sub>Every folder by size</sub></td>
    <td width="50%" align="center"><a href="docs/safe.webp"><img src="docs/safe.webp" alt="What is safe to delete, with four caches ticked"></a><br><sub>What is safe to delete, with four caches ticked</sub></td>
  </tr>
</table>

<p align="center"><sub>The files in the pictures are made up.</sub></p>

## What was tested

| System | State |
|---|---|
| Linux | Used on Kubuntu 26.04; all tests pass there and on Ubuntu 24.04 |
| Windows | Used by hand on Windows 11 in a virtual machine: scan, Recycle Bin and undo. All tests pass on Windows Server 2025. Not tried yet on a PC with a graphics card |
| macOS | All tests pass on macOS 15 (Apple Silicon), the real Trash included. Nobody has clicked through the window yet |

On each of these, Python, pip, npm, Go, Cargo, Chrome and Edge lost their caches and worked as before, with browser logins kept. Try it with something you can miss first.

## Build

Needs [Rust](https://rustup.rs) 1.88 or later.

    cargo build --release

The app is then `target/release/disk-cleaner` (`.exe` on Windows). On a Mac, `cargo run --example mac_app` makes `dist/Disk Cleaner.app`. `cargo test` runs the tests; on Windows and macOS they put two small files in the trash and take them out again.

## Use

It offers your drives and your home folder. The last result shows at once; when that is more than an hour old it is made again in the background, while you can keep working with it. `disk-cleaner /some/folder` opens one folder.

Keys: arrows, Space ticks, Enter opens, Backspace goes back, Delete moves to the trash (Command and Backspace on a Mac), Ctrl+Z undoes, Ctrl+F searches.

- `disk-cleaner --scan /some/drive` reads a drive without a window and says how long it took.
- `disk-cleaner --safe /some/drive` prints what the last scan offers as safe, and what it held back and why. It deletes nothing.

**Folders that must always stay** go in `keep.txt`, one per line. Behind ` = ` you can put a warning for everything in it:

    /data/photos
    /data/shop = Part of the web shop. It stops working without this.

It sits in `~/.config/disk-cleaner/` on Linux, `%APPDATA%\disk-cleaner\` on Windows and `~/Library/Application Support/disk-cleaner/` on macOS.

## What "safe" means

A folder is only called safe when all of this is proven, again right before it goes:

1. It has the right name in the right place: a browser cache in an app's folder, Unreal's `Intermediate` next to a `.uproject`, and so on.
2. Everything in it is of a kind that program writes there. One unknown file, or a code project, and it stays.
3. What it is made from is still there: the Python code, the Unreal project, the public package index.
4. No running program uses it.

`cargo test programs_make_it_again -- --ignored --nocapture` checks this with the real programs: it lets Python, pip, npm, Go, Cargo and browsers fill their caches in an empty home folder, throws those away, and checks that everything works as before and that the browser still knows its login.

### Good to know

- Windows: only fixed drives are offered, because USB sticks have no Recycle Bin. Something too big for the Recycle Bin stays where it is.
- macOS: the app only sees the size of the Trash, and can only empty it, with Full Disk Access (System Settings, Privacy & Security). Otherwise empty it in Finder.

## Code

- `src/os/` holds everything that differs per system: the trash, drives, open files, reading a folder.
- `src/scan.rs` reads a drive with several threads, in disk order. `tree.rs` holds and saves the result.
- `src/safety.rs` decides what is called safe and what the hover text warns about. When in doubt it is not safe.
- `src/trash.rs` has the rules for what may never go.
- `src/rings.rs` draws the chart, `app.rs` the window, `look.rs` colours and controls.
- `src/demo.rs` plays a list of steps and saves pictures: `DISK_CLEANER_DEMO=steps.txt disk-cleaner /some/test/folder`.

## Licences

[MIT](LICENSE): use it, change it and share it as you like. The Geist font in `assets/` is under the [SIL Open Font License](assets/OFL.txt).
