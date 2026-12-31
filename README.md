# Tessera

A fast, native messenger for the Matrix network, written in Rust: encrypted
chats and group calls on Linux and Windows, without a browser engine.

![A conversation with a picture, reactions and a reply](docs/conversation.png)

Tessera is an independent Matrix client. Its interface follows Element's, so you
will find everything where you expect it, with orange as the accent. It also shows
when people were last active, lets you hide a screen someone shares, and moves as
little as possible to spare your processor. Thanks to
open protocols you can write to and call people who use other Matrix apps,
Element and Element Call among them. It was made with
[Claude Code](https://claude.com/claude-code), Anthropic's coding agent.

| Group call with a shared screen | Light theme, formatting and polls |
| --- | --- |
| ![Group call](docs/call.png) | ![Light theme](docs/light.png) |

| Unread threads of all rooms | Checking the camera before joining |
| --- | --- |
| ![Unread threads](docs/threads.png) | ![Before a call](docs/lobby.png) |

The people and messages in the pictures are made up.

## Download

[Releases](https://github.com/croxtyl/tessera/releases) have builds for
64-bit Intel and AMD computers (AMD64). `SHA256SUMS` lists the checksums.

- **Linux**: needs glibc 2.35 or newer (Ubuntu 22.04, Debian 12, Fedora 36).
  Unpack `tessera-<version>-linux-amd64.tar.xz` and start `./tessera`, or run
  `packaging/install.sh` in it to put it into `~/.local` with a menu entry;
  `--remove` undoes that.
- **Windows** 10 and 11, with an installer: `tessera-<version>-windows-amd64-setup.exe`
  installs for your user only, without administrator rights, and adds an entry to
  the Start menu. To update, run the newer one. Uninstalling keeps your messages
  and keys.
- **Windows**, portable: unpack `tessera-<version>-windows-amd64-portable.zip` and
  start `tessera.exe`. Everything stays in the folder `data` next to it, so it can
  be on a USB stick. Whoever has that folder has your account. To update, replace
  the other files and keep `data`. Without the file `portable.txt`, it keeps its
  data in your user profile, as an installed Tessera does.

The Windows programs aren't signed, so SmartScreen may ask first.

New versions aren't installed by themselves. Tessera can look for one once a day,
if you turn that on in the settings.

## Build

    cargo run --release

Building needs Rust and a C and C++ toolchain. The first build downloads a
prebuilt WebRTC library.

- On Linux it also needs clang 21 or newer and the development files of ALSA,
  GLib and, for widgets, WebKitGTK 4.1. `.github/linux-packages.sh` has the
  package names for Ubuntu.
- On Windows, use the MSVC toolchain. Install NASM or set
  `AWS_LC_SYS_PREBUILT_NASM=1`, and set `CARGO_TARGET_DIR` to a short path like
  `C:\t`: WebRTC's folders are deep, and Windows limits how long a path can be.

Some features use what is installed:

- `ffmpeg` plays audio and video and records voice messages. On Windows,
  `ffmpeg.exe` and `ffprobe.exe` have to be in the `PATH` or next to `tessera.exe`.
- `bubblewrap`, on Linux, runs ffmpeg without network and without your files,
  because it reads files that strangers send. Without it ffmpeg runs like any
  other program.
- Hunspell dictionaries turn on spell checking. They can also be put into
  `dictionaries` in the data folder.
- A keyring (GNOME Keyring, KWallet, Windows Credential Manager) keeps the
  session's secrets. Without one they are in a file in the data folder that only
  you can read.
- `tessera-widget`, next to `tessera`, shows widgets. It is a program of its own,
  so the web engine is only in memory while a widget is open. It needs WebKitGTK
  4.1 on Linux and WebView2 on Windows, which Windows 11 comes with.

On Windows, `matrix:` links open the app once that is turned on in the settings.
Without OpenGL, as in many virtual machines, the window is drawn with DirectX 12.
ffmpeg has no sandbox there.

The Windows programs can also be made on Linux, with clang, `lld-link`, `llvm-rc`
and Microsoft's SDK, which [xwin](https://github.com/Jake-Shadle/xwin) downloads
after you accept its licence.

## Several accounts

Each account has a window, keys and settings of its own. Add one under
"Other accounts" in the menu of your picture, or start `tessera --profile work`.

## Security

- Messages, files and calls are end-to-end encrypted like in Element, by the same
  library (matrix-rust-sdk). In an encrypted call, sound and pictures that arrive
  without encryption aren't played.
- You are told when someone signs in to your account, and when the identity of a
  person you talk to is replaced. If you had verified them, nothing is sent to an
  encrypted room until you decide.
- Settings can limit messages and calls to verified sessions, and hide your IP
  address in direct calls behind your server's relay.
- Sign-in and call servers have to use HTTPS, unless your homeserver itself is
  reached without it. The app sends no usage data. Looking for updates, which asks
  GitHub for the newest version, is off until you turn it on.
- While you use the window, others can see that you are online, as with Element. The
  settings under "Preferences" turn that off.
- PDF files are drawn by a separate run of the program that is stopped when it
  takes too long. On Linux with `bubblewrap` it sees neither your home folder nor the network.
- Photos lose the place and camera written into them before they are sent.
  Blurring what is behind you in a call happens on your computer.

## What Element has and Tessera doesn't

Conversations:

- Looking into a public room before joining it.
- One list of the mentions in all rooms.
- A map inside the app. Places open in the browser.
- Sharing where you are live. A place can be sent, and live places of others are shown.
- Seeing the formatting while you write, an experiment in Element. Tessera has Markdown.
- Unpinning all messages at once, and hiding messages that wait for a moderator,
  another experiment.

Calls:

- Joining a call from a link without an account, as on Element Call's website.
- Jitsi conferences, the older kind of group call.
- Passing a call on to someone else, and a dial pad.

Account and rooms:

- Setting a new password when you forgot the old one. Your server's website or
  another app can do that.
- Notifications by email, and inviting people by email address through an
  identity server.
- Integration managers, which set up bots, bridges and sticker packs in a room.
  Widgets and stickers that are there already work.
- Receiving message keys while none of your sessions is signed in ("dehydrated devices").
- Sending reports with logs to the developers (`/rageshake`).

Tessera speaks English, French, German, Polish and Spanish; Element speaks about
forty languages. There is no version for macOS or for the browser. The Windows
version was tried in Wine, but not yet on a real Windows.

Codes for signing in and verifying are shown for the other device to scan;
Tessera doesn't scan them itself, just like Element on the desktop.

Data is in `~/.local/share/tessera`, on Windows in `%APPDATA%\tessera\data`.
A file named `portable.txt` next to the program makes it use `data` beside itself
instead, and no keyring. Set `TESSERA_DATA_DIR` to use another folder.

## Install

From the source, on Linux:

    cargo build --release --workspace
    packaging/install.sh            # into ~/.local; --remove undoes it

On Arch, run `makepkg -si` in `packaging/arch`. Both add a menu entry that also
opens `matrix:` links.

## Layout

- `src/backend`: the Matrix client. Runs on its own thread, takes `Command`s,
  publishes a `State`.
- `src/call`: MatrixRTC signalling, media keys, LiveKit media, direct calls,
  camera and screen capture.
- `src/desktop`: tray, autostart and single instance, for each system.
- `src/ui`: draws the `State`. Never waits for the network.
- `crates/widget-host`: the window for one widget.
- `crates/backdrop`: blurs or replaces what is behind someone in front of the camera.
- `vendor`: other people's code with changes, see its README.
- `assets`: fonts. `icons.py` makes the one with the icons.
- `lang`: translations, one line per text. The English text is the key.

## Test

    cargo test

`tests/screens.rs` draws the interface without a window; set `TESSERA_SHOTS` to
a folder to keep the pictures. The ones in `docs` are made anew with
`cargo test --test screens -- --ignored pictures_for_the_readme`.

The tests in `tests/live.rs` need a disposable homeserver with open
registration, users `alice` and `bob` (password `test-pass-<name>`), and a
MatrixRTC service. `browser_sign_in`, `sign_in_by_code` and `widget_window` say in their comments
what else they need, and `signing_in_again` needs `TESSERA_TEST_SHORT_HS`, a
homeserver whose `session_lifetime` is about 15 seconds. The tests set process-wide state, so run one at a time:

    TESSERA_TEST_HS=http://127.0.0.1:8008 cargo test --test live -- --ignored --exact encrypted_call

Also run the calls with a LiveKit address that starts with `wss://`, as every real server
has one; `SSL_CERT_FILE` names the certificate of your own authority. Plain `ws://` doesn't
touch the encryption of the connection, and so once hid that no call could connect.

`tests/portal.rs` shares a screen the way it works on Wayland. It brings a desktop portal of
its own, so there is nothing to click and the real one isn't asked. It needs PipeWire,
GStreamer with its PipeWire plugin, and Python with `dbus` and `gi`:

    dbus-run-session cargo test --test portal -- --ignored

`tests/element.rs` runs Tessera against the real Element desktop app, which it
starts out of sight with a throwaway profile: messages, verification and keys,
direct calls, group calls in both of Element Call's modes, ringing and rooms.
It needs `node`, `gamescope`, `dbus-run-session` and `ffmpeg`, a homeserver
named `tessera.test`, and for the calls a MatrixRTC service, whose address goes into `TESSERA_TEST_RTC`.
Set `ELEMENT_DESKTOP` to the app, and `TESSERA_SHOTS` to a folder to get a picture
of Element whenever a step fails:

    ELEMENT_DESKTOP=/usr/bin/element-desktop TESSERA_TEST_RTC=http://127.0.0.1:8070 \
      TESSERA_TEST_HS=http://127.0.0.1:8008 \
      cargo test --test element -- --ignored --exact --nocapture messages

`tests/memory.rs` tells how much memory reading many rooms and a call take. For the
first, `mem` (password `test-pass-mem`) has to be in forty rooms or more with a history
and pictures. `TESSERA_TEST_MOST_MB` makes it fail above that many megabytes:

    TESSERA_TEST_HS=http://127.0.0.1:8008 cargo test --test memory -- --ignored --nocapture a_long_session

Test sessions stay out of your keyring unless `TESSERA_TEST_KEYRING` is set.
Setting `TESSERA_NO_KEYRING` does the same for the app itself.

## Release

Pushing a tag named like a version starts `.github/workflows/build.yml`. It checks
and tests first, then builds for Linux and Windows, makes the installer
(`packaging/windows.nsi`) and tries it, and publishes the result, with
that version in the programs. If the tag already has a release, for example one written on
GitHub, the files are added to it. When a test fails, nothing is built. "Run workflow" on
GitHub does the same without publishing; the packages are then on the run's page. Other pushes
start no build, so run `cargo test` and `cargo clippy --all-targets` yourself.
`advisories.yml` looks every week for known vulnerabilities in the libraries:

    git tag v1.25.32
    git push origin v1.25.32

`v1.26.0-rc.1` makes a pre-release. When a new dependency has a license that
`about.toml` doesn't list, the build stops, so that someone looks at it.

## License

Copyright (C) 2026 the Tessera authors

This program is free software: you can redistribute it and/or modify it under
the terms of the GNU Affero General Public License as published by the Free
Software Foundation, either version 3 of the License, or (at your option) any
later version. It comes without any warranty. See [LICENSE](LICENSE).

These are the terms Element Web and Element Call are offered under as well, so
their code may be used here. Tessera takes the arrangement and measures of its
interface from Element Web's and Element Call's style sheets, its icons from
Element's design system Compound (AGPL-3.0-or-later, see `assets/icons-LICENSE.txt`),
and some texts and translations from Element's; its program code and logo are its own.
[NOTICE](NOTICE) says whose work that is, and what to mind about later versions of the AGPL. The
libraries in it, the Inter font (SIL Open Font License) and the
model that finds people in a picture (MediaPipe's selfie segmenter by Google,
Apache License 2.0), both in `assets`, have licenses of their own, which each
download lists in `THIRD-PARTY-LICENSES.txt`. `vendor` has a changed copy of
LiveKit's WebRTC bindings (Apache License 2.0); its README says what is different.

The project is not affiliated with or endorsed by Element or The Matrix.org
Foundation. Element is a trademark of Element Software Inc.
