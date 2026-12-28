Shows what fills a drive, and moves what you tick to the trash.

| System | File | How |
|---|---|---|
| Linux (x86_64) | `disk-cleaner-linux-x86_64.tar.gz` | Unpack it and run `disk-cleaner`. Needs glibc 2.35 or later (Ubuntu 22.04, Debian 12, Fedora 36), and `libxkbcommon-x11` on an X11 desktop |
| Windows 10 and 11 | `disk-cleaner-windows-x86_64.exe` | Start it. It is not signed, so SmartScreen may warn: More info, Run anyway |
| macOS 11 or later | `disk-cleaner-macos.zip` | Unpack it and open the app. It is not signed by Apple, so the Mac refuses it the first time: System Settings, Privacy & Security, Open Anyway |

**Tested on:** Linux by hand, on Kubuntu 26.04. On Windows Server 2025 and macOS 15 all tests pass, and a script opened the window, moved a file to the trash and put it back. Nobody has used it by hand on a Windows PC or a Mac yet, so please open an issue if something is off there.

`SHA256SUMS` has the checksums of the files.
