# Clicky for Linux: build plan

26 December 2026

Build a new native Linux app in Rust and GTK4 that matches the open-source Clicky: hold a key, ask out loud, hear the answer, and watch a blue cursor fly to the right button.

The AI side ports easily. The hard part is the desktop: Wayland blocks an ordinary app from drawing over the screen, reading the pointer or listening for a global key. Each desktop needs its own route, and GNOME most likely needs a small Shell extension.

- **Order:** GNOME on Wayland first, because it is the desktop in daily use for testing each build. KDE Plasma, Hyprland, Sway, niri and COSMIC follow together, since one overlay method covers them all. X11 comes last.
- **NixOS:** a flake and NixOS module from the first milestone. NixOS virtual machines also serve as the test bench for every desktop.
- **Keys:** users bring their own API keys, stored in the system keyring. A typical question costs about $0.02.
- **First step:** a small GNOME prototype that proves overlay, hotkey and capture before any product code is written.

## What there is to build from

The [public repository](https://github.com/farzaa/clicky) is the original April 2026 Mac app, under the MIT license. Newer work is private, so [today’s HeyClicky](https://www.heyclicky.com) features such as agents, on-screen drawing, app connections and computer control have no source to port.

| Part of the Mac app | On Linux |
| --- | --- |
| System prompt, `[POINT:x,y:label:screenN]` tag, conversation history | Reuse as is |
| Claude streaming, AssemblyAI websocket, ElevenLabs voice | Same services, rewritten in Rust |
| Cloudflare Worker that holds the API keys | Optional. It has no login, so anyone who learns the URL can spend the keys |
| Cursor flight, waveform, speech bubble | Redraw in GTK4, same motion |
| Screen capture, global key, overlay window, menu bar panel | Replace fully, since these are Apple-only |
| Onboarding video, music, sounds and `steve.jpg` | Leave out. The MIT license may not cover third-party media |

### Existing Linux ports

Several community ports exist. None of the five read in detail draws a native Wayland overlay, which is the gap this project fills.

| Project | What it offers | Why not simply adopt it |
| --- | --- | --- |
| [Zov](https://github.com/shahmerrkhan/zov), formerly heyclicky-linux | Python and PyQt6, MIT, about 18,500 lines plus 16,400 of tests, active in December 2026. Screen questions, writing help, Claude Code jobs, offline speech and voice | X11 only. Its README says Wayland isn’t supported yet, and window, typing and idle handling call X11 directly. Uses Gemini, not Claude, for screen questions |
| [clicky-desktop](https://github.com/tornikegomareli/clicky-desktop) | Rust, MIT, about 6,300 lines, full voice-to-pointing loop | Its overlay can show up as a normal window in the dock, a [known open problem](https://github.com/tornikegomareli/clicky-desktop/blob/main/.github/ISSUE_TEMPLATE/linux-overlay-dock.md). No commits since April 2026 |
| [ClickyX](https://github.com/unn-Known1/clickyX) | Rust and Tauri, MIT, about 36,000 lines, active | Far wider scope, no layer-shell overlay, limited Wayland support |
| [clicky-linux](https://github.com/AiesTreiA/clicky-linux) by AiesTreiA | Python and PyQt6, MIT, about 1,900 lines | Runs on Wayland only [through XWayland](https://github.com/AiesTreiA/clicky-linux/blob/main/clicky_linux/__init__.py), the X11 compatibility layer. Last commit 2 November 2026 |
| [notclicky](https://github.com/DavidIfebueme/notclicky) | Rust and GTK4 | On Wayland it shows a notification instead of an overlay. No license file |

**Recommendation:** start a new repository and borrow from the MIT-licensed ports, with credit.

- **From clicky-desktop:** the point-tag parser, coordinate mapping, flight curve and audio conversion, which are already Rust.
- **From Zov:** the design of its offline speech (whisper.cpp) and voice (Piper), and its safety rules, such as never pressing Send. These are Python, so they are a reference, not code to copy.
- **From AiesTreiA’s port:** the XWayland overlay as a shortcut to test in milestone 0. If it holds up, GNOME may not need an extension for the overlay.

Extending Zov is the closest alternative. It makes sense only if X11 is the main target, because Wayland support would mean replacing its desktop code.

## What each desktop allows

GNOME is the outlier and cannot be skipped. GNOME 50 [removed its X11 session](https://www.ghacks.net/2026/03/20/gnome-50-releases-with-x11-session-support-removed-and-wayland/), and Ubuntu 26.04 LTS and Fedora 44 ship it.

| Desktop | Draw over the screen | Hold-to-talk key | Follow the pointer |
| --- | --- | --- | --- |
| KDE Plasma | Layer shell | Portal | KWin script |
| Hyprland | Layer shell | Portal | Hyprland socket |
| niri | Layer shell | Portal, [from its next release](https://niri-wm.github.io/niri/Global-Shortcuts.html) | Screen-share stream |
| Sway | Layer shell | Sway key binding | Screen-share stream |
| COSMIC | Layer shell | COSMIC shortcut, press to start and stop | Screen-share stream |
| GNOME 48 or later | Our Shell extension | Portal | Our Shell extension |
| X11 (Xfce, Cinnamon and others) | Click-through window | X11 key grab | X11 query |

- **Layer shell** is the Wayland protocol for panels and overlays. [Current support](https://wayland.app/protocols/wlr-layer-shell-unstable-v1) covers KWin, Hyprland, Sway, niri and COSMIC, but not GNOME’s Mutter.
- **Portal** means the [Global Shortcuts portal](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.GlobalShortcuts.html). It reports both press and release, which hold-to-talk needs, and the user confirms the key once. [KDE](https://github.com/KDE/xdg-desktop-portal-kde/blob/master/data/kde.portal), [GNOME](https://github.com/GNOME/xdg-desktop-portal-gnome/blob/main/data/meson.build) and [Hyprland](https://github.com/hyprwm/xdg-desktop-portal-hyprland/blob/master/hyprland.portal) provide it. [COSMIC](https://github.com/pop-os/xdg-desktop-portal-cosmic/blob/master/data/cosmic.portal) and the [wlroots portal](https://github.com/emersion/xdg-desktop-portal-wlr/blob/master/wlr.portal) used by Sway do not.
- **Pointer routes** come from my knowledge of each desktop and are not tested yet. Milestone 0 checks them. Where none works, the buddy rests in a screen corner and flies out from there.
- **Default key:** Ctrl+Alt+Space. The Mac’s modifier-only Control+Option is unlikely to work through the portal.

### Screenshots

Use the ScreenCast portal on every Wayland desktop. The user picks their screens once, and a [restore token](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.ScreenCast.html) lets later sessions start without asking. The stream opens when the key is pressed and closes after the answer, so Clicky sees nothing in between. The one-shot Screenshot portal is the fallback.

## Architecture

One core runs the conversation, and a thin desktop layer hides the differences between desktops. A new desktop means a new route in that layer, with no change to the core.

```mermaid
flowchart TB
  panel["Panel and tray"] <--> core["Core: listen, think, speak, point"]
  core <--> ai["AI services: AssemblyAI, Claude, ElevenLabs"]
  core <--> layer["Desktop layer: overlay, hotkey, capture, pointer"]
  layer --> ls["Layer-shell desktops: KDE, Hyprland, Sway, niri, COSMIC"]
  layer --> gnome["GNOME: Shell extension over D-Bus"]
  layer --> x11["X11 desktops: click-through window"]
```

| Job | Choice | Reason |
| --- | --- | --- |
| Language | Rust | One small binary, good portal and PipeWire libraries, and reusable MIT code |
| Overlay and panel | GTK4, libadwaita, [gtk4-layer-shell](https://github.com/wmww/gtk4-layer-shell) | Native look, and layer shell without a browser engine |
| Portals | `ashpd` | Shortcuts and screen capture through one library |
| Audio | PipeWire | Default on current desktops, with echo handling available |
| Tray | StatusNotifierItem | Works on KDE and most bars. On GNOME our extension adds the button |
| Secrets | Secret Service keyring | No keys in config files |
| Control | `clicky` command (`listen start`, `listen stop`, `listen toggle`) | Lets any compositor bind a key, and makes testing scriptable |

### AI services and cost

Listening and speaking run offline by default, at no cost. AssemblyAI and ElevenLabs stay as an optional setting with your own keys, and the app never switches to them by itself. Every service sits behind a swappable interface. Default to Claude Sonnet 5.6, with Opus 5.6 and Haiku 5.5 selectable. The Mac code still names Sonnet 4.6, which is an older and dearer model.

One question with one 1280×720 screenshot costs about **$0.024** with the paid speech services. With offline speech only the Claude row remains, about $0.008:

| Step | Assumption | Cost |
| --- | --- | --- |
| Speech to text | 10 seconds at [$0.30 an hour](https://www.assemblyai.com/pricing) | $0.001 |
| Claude Sonnet 5.6 | 3,000 tokens in, 150 out, at [$2 and $10 per million](https://platform.claude.com/docs/en/about-claude/pricing) | $0.008 |
| ElevenLabs Flash | 400 characters at [$0.04 per 1,000](https://elevenlabs.io/pricing/api) | $0.016 |

The screenshot is [about 1,200 of those tokens](https://platform.claude.com/docs/en/build-with-claude/vision). Clicky resizes it before sending, so the coordinates Claude returns match the image.

## Packaging

### NixOS

The flake lives in the main repository and provides four things:

- **Package:** builds for x86\_64 and aarch64, with GTK, PipeWire and the GNOME extension wired in. No hard-coded `/usr` paths.
- **NixOS module:** `programs.clicky.enable = true` installs the app and turns on portals. That matters on Hyprland, Sway and niri, because NixOS leaves [`xdg.portal.enable` off by default](https://github.com/NixOS/nixpkgs/blob/nixos-26.11/nixos/modules/config/xdg/portal.nix) and the right portal must be added.
- **Home Manager module:** settings, autostart and the compositor key binding, for people who manage their desktop there. API keys are read from a file path, never written into the Nix store.
- **Tests and dev shell:** virtual machines for KDE, GNOME, Sway and Hyprland check overlay, capture and hotkey on each change.

Support NixOS 26.05 and 26.11. Submit to nixpkgs after the first stable release.

### Other distributions

| Format | Covers | Note |
| --- | --- | --- |
| `.deb` and `.rpm` | Ubuntu, Debian, Fedora, openSUSE | Main download |
| AUR package | Arch and derivatives | Built from the release tag |
| Flatpak on Flathub | Everything else | Cannot install the GNOME extension, so GNOME users add it from extensions.gnome.org |

Skip AppImage at first. It gives the desktop no installed app entry, and portals use that entry to [identify the app](https://github.com/flatpak/xdg-desktop-portal/blob/main/data/org.freedesktop.host.portal.Registry.xml).

## Milestones

Each milestone ends in something that can be run and has a clear pass condition. Milestone 0 decides whether the rest of the plan stands.

1. **M0, prove it on GNOME.** A throwaway program draws a click-through triangle, reacts to key press and release, takes a screenshot and reads the pointer. It compares a Shell extension with an XWayland window.
   - *Passes when* all four work on a real GNOME machine, and two screens at different scales have been checked.
2. **M1, first full conversation.** Core, AI services, GNOME overlay and command-line control, plus the Nix flake.
   - *Passes when* “where do I click to do this?” gets a spoken answer and the buddy lands on the right control, on GNOME.
3. **M2, everyday app.** Panel, tray, first-run setup, keyring, multiple screens, autostart, and clear messages when a permission is missing.
   - *Passes when* a new user gets from install to first answer without opening a terminal.
4. **M3, the other desktops.** The layer-shell overlay for KDE, Hyprland, Sway, niri and COSMIC, then the X11 window.
   - *Passes when* the M1 test passes on each of those five desktops and on Xfce.
5. **M4, public release.** NixOS modules, `.deb`, `.rpm`, AUR, Flatpak, and tests on every change.
   - *Passes when* each package installs on a clean machine and completes one conversation.
6. **Later.** An optional local model for the answers, then agents and computer control. These copy the current HeyClicky, so they need their own design.

### M0 results so far

Every check passed on a real machine on 26 December 2026: NixOS 27.05, GNOME 51.1 on Wayland, one 1920×1200 screen at 100%. Display scaling and a second screen have only been tested in simulated sessions.

| Check | Result | Tested on |
| --- | --- | --- |
| Extension draws the buddy, follows the pointer and lets clicks through | Works | GNOME 48, 49, 50, 51 |
| Buddy lands on the target at 125% scaling, over a full-screen app | Works, on the exact spot | GNOME 51 |
| Hold-to-talk through the portal, from another app | Press and release both arrive | GNOME 51 |
| Screenshot through the portal | Asks once, then about 0.1 seconds | GNOME 51 |
| Screen stream through the portal | Asks once, then opens in under 0.1 seconds | GNOME 51 |
| XWayland window instead of the extension | Stays above a normal window and lets clicks through | GNOME 51 at 100% scaling |

On the real machine, the second screenshot took 0.5 seconds and reopening the screen stream took 0.03 seconds. M1 uses the screenshot anyway. It is taken while you are still speaking, so nobody waits for it.

- **The extension may become optional.** XWayland can draw and point. Following the pointer over Wayland apps still needs the extension.
- **First-run setup needs a real window.** GNOME refuses the screenshot permission dialog unless the app asking has the focus, so a background program cannot request it.
- **GNOME describes the shortcut in the system language.** The app must show that text as it is and never try to read the keys out of it.

### State of version 0.6

Version 0.6 stops listening as soon as the keys are let go in any order. The user can circle something while speaking, and Linux Buddy remembers how they like their answers. The new look uses GNOME's own building blocks (libadwaita), and the picture board is made of glass.

### State of version 0.5

Version 0.5 makes guided steps faster: a click counts while the voice is still speaking, the arrow no longer waits for the voice, and the fixed pause after a click became a check whether the screen has settled. The arrow hides while it is not in use, an icon in the top bar shows the state, and a test of every feature measures all durations on the real machine. Its results decide what gets faster next.

### State of version 0.4

Version 0.1 works on the real machine with a real Claude key: a spoken question gets a spoken answer, and the arrow points to the right spot. Version 0.4 adds drawings, a picture board, guided steps, captions with next questions, dictation, and a main window with history, usage, a monthly limit and settings. It was tested in a simulated GNOME 51 session with a stand-in for Claude, and the extension also on GNOME 48, 49 and 50. How well the real Claude draws and guides is still open. [FEATURES.md](../FEATURES.md) lists what is done and what is left.

### M1 results so far

The first version runs in a simulated GNOME 51 session with a stand-in for Claude. A question spoken into a virtual microphone was understood, answered aloud, and the arrow landed on the named spot. A real Claude answer and a real machine are still open, so M1 is not closed yet.

| Part | Choice | Measured |
| --- | --- | --- |
| Listening | Parakeet v3, on the computer | German and English correct, under 1 second per question |
| Voice | Supertonic 3, on the computer | About 0.8 seconds for 7 seconds of speech |
| Paid speech | AssemblyAI and ElevenLabs, off by default | Only tested against stand-in servers |

- **Norwegian is not supported offline.** Neither model knows it. Whisper understands it but is slower, and the voice would need another model.
- **The four points from the prototype review are fixed.** They are listed at the end of this document.

## How it will be built

From M1 on, the code follows the archived skills package (Everything Claude Code). It has no GTK, GNOME, Wayland or NixOS guidance, so those parts follow the official documentation.

| Area | Rule for this project | Taken from |
| --- | --- | --- |
| Tests | Write the test first. At least 80% line coverage, not counting generated code and system bindings. AI services are replaced by fakes in tests. | tdd-guide, rust-testing |
| Whole-app check | Every milestone runs in a virtual GNOME session: hold the shortcut, ask, see the arrow land. | tdd-guide |
| Rust code | `cargo fmt` and `cargo clippy -- -D warnings` must pass. No `unwrap()` outside tests. Listening, thinking, speaking and pointing are one explicit state type. | rust-patterns, rust-reviewer |
| Secrets | API keys live in the system keyring, never in code, config files, the Nix store or logs. | security rules |
| Outside data | AI answers are treated as untrusted: coordinates are checked, text is shown as plain text, and an answer can never run a command. | security-reviewer |
| Dependencies | `cargo audit` and `cargo deny check` run on every change. | rust security rules |
| Accessibility | Text contrast of at least 4.5:1, everything usable by keyboard, answers available as text and to the Orca screen reader. | accessibility |
| Review | A code review and a security review before each milestone closes. No critical or high finding stays open. | code-reviewer, security-reviewer |

The Flox skill is not used, because the Nix flake already provides the development environment.

### What the review of the prototype found

These four points must be fixed in the M1 extension. They do not affect the current test.

- **Any app can steer the arrow.** The extension accepts calls from every program in the session, which could show misleading text or read the pointer position. M1 accepts calls only from the app itself.
- **Labels have no length limit, and coordinates are not checked for invalid numbers.** M1 rejects both before drawing.
- **The label is hard to read for some people.** White on the current blue has a contrast of 3.9:1, below the 4.5:1 minimum. M1 uses a darker blue.
- **The flight ignores the reduced-motion setting.** When animations are off in GNOME, M1 places the arrow directly.

## Risks

| Risk | Response |
| --- | --- |
| A GNOME release breaks the extension | Keep it tiny: draw, report the pointer, nothing else. Test against each GNOME beta. An XWayland window is the fallback to try in M0 |
| The buddy points at the wrong place with mixed or fractional scaling | Map coordinates per screen, never across the whole desktop, and test mixed scales from M0 |
| Portal prompts confuse people or come back | First-run setup explains each one, and a `clicky doctor` command says what is missing |
| Screenshots contain private data | Capture only on key press, show a visible sign while capturing, store nothing on disk, send no telemetry |
| The name or logo draws a complaint | See the first open question |

## Open questions

- [ ] **Name.** The MIT license covers the code, not the HeyClicky brand, and the README says ports are [community-made, not official](https://github.com/farzaa/clicky#readme). Should this have its own name, or will you ask Farza for permission? A distinct name is the safer default.
- [ ] **Scope.** Is matching the open-source app enough for version 1? This plan assumes so.
- [ ] **Keys.** Are personal API keys acceptable? A hosted service would need accounts, billing and abuse protection.
