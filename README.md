# Linux Buddy

An on-screen helper for Linux: hold a key, ask out loud, hear the answer, and watch an arrow fly to the right button. It is based on the idea and the open-source code of [Clicky](https://github.com/farzaa/clicky) for macOS, and it is not an official HeyClicky product. "Linux Buddy" is a working name.

## Status

Version 0.5, for GNOME 48 to 51 on Wayland. [What it can do](FEATURES.md). Other desktops follow, see the [plan](docs/plan.md).

## Install on NixOS

In a terminal, in this folder:

```sh
nix-env -f . -i
```

The first time, this takes several minutes because the app is compiled. Then log out and log in again, so that GNOME finds the extension that draws the arrow.

With flakes, add this repository as an input and import `linux-buddy.nixosModules.default` instead. Do not let the input follow your own nixpkgs: the app needs the exact version of the speech library that `flake.lock` names.

To remove it, run `nix-env -e linux-buddy` and delete `~/.local/share/linux-buddy`.

## Install on other distributions

Each [release](https://gitlab.com/fabio-totti-05/linux-buddy/-/releases) from 0.6.0 on has packages for PCs with an Intel or AMD processor and GNOME 48 or newer. Download the one for your system, open a terminal in the folder with the download, and run the command:

| System | File | Install | Remove |
| ------ | ---- | ------- | ------ |
| Debian 13, Ubuntu 26.04 or newer | `.deb` | `sudo apt install ./linux-buddy_*.deb` | `sudo apt remove linux-buddy` |
| Fedora 44 or newer | `.rpm` | `sudo dnf install ./linux-buddy-*.rpm` | `sudo dnf remove linux-buddy` |

Then log out and log in again. Removing Linux Buddy keeps the history and the speech models in `~/.local/share/linux-buddy`.

## Set up

Open "Linux Buddy" from the app overview and go through the window from top to bottom:

1. **Offline speech:** download the speech models once (620 MB).
2. **Claude API key:** create one at [platform.claude.com](https://platform.claude.com) and paste it. It is stored in your keyring.
3. **Screenshots:** allow them.
4. **Keys to hold:** accept Ctrl+Alt+Space to ask and Ctrl+Alt+V to dictate, or choose other keys.

The steps disappear once they are done. After that, the window has four pages:

- **Home:** the last answer, and the keys to hold.
- **History:** past questions with their answers and pictures. Delete one or all, or switch the history off in the settings.
- **Usage:** answers and estimated cost, and a monthly limit in dollars. You get a notice at 80%, and at 100% Linux Buddy stops asking Claude until the next month or until you raise the limit.
- **Settings:** Claude model, language, captions, voice, speed, look of the arrow, icon in the top bar, keys, start at login, a check of everything that has to work, and a test of every feature.

Then hold the key in any app, ask your question, and let go. You can close the window. The app keeps running until you choose "Quit" in the menu of its icon in the top bar, or log out.

The arrow next to the mouse shows only while Linux Buddy is in use, and fades out a second later. To see it all the time, change that in the settings or in the menu of the icon.

## Icon in the top bar

The icon shows whether Linux Buddy is ready, listening, thinking, speaking, writing down what you say, or waiting for your click. It jumps whenever that changes, unless animations are switched off in GNOME, and it is orange while the microphone is on, like GNOME's own symbol. A microphone stands for a question, and a pencil for a dictation. The microphone is filled according to its volume, and gray while it is muted, just like GNOME's. Its menu opens the window, stops the current answer, keeps the arrow visible, and quits. You can hide the icon in the settings.

If you hide it, or if an app fills the whole screen, the color of the arrow next to the mouse still shows whether the microphone is on: red while you ask, and green while you dictate.

## Guided steps

Ask "Guide me through it" or "Show me step by step". The arrow points at the first thing to click and waits. You do not have to let Linux Buddy finish speaking. After your click, it looks at the screen again and shows the next step, up to 15 steps. If a step needs typing, do it, then hold the key and say that you are ready. A short tap on the key ends the guide.

Each step is a separate question to Claude, with new pictures of your screens.

## Circle what you mean

While you hold the key and speak, a tail like that of a shooting star follows the mouse. Circle something and ask "What is this?". Claude gets a close-up of the circled area together with the picture of the screen. The tail fades right away, but Linux Buddy remembers the whole circle. You do not have to click.

## Whole pages

You don't have to scroll before you ask. If the answer is further up or down in the window you are using, Linux Buddy reads the text of the whole page: "Does this page say anything about refunds?", "Sum up this article." Your page does not move.

It gets the text only, so it can't tell what is in a picture that is not on the screen. The arrow can't point there either. Instead, Linux Buddy says which way to scroll and under which heading to look.

| App | Whole pages |
| --- | --- |
| Firefox, GNOME Text Editor | Work |
| Chromium | Works if you start it with `--force-renderer-accessibility`. Other browsers and apps that are built on it, such as Chrome or Brave, should need the same option. On NixOS: `chromium.override { commandLineArgs = "--force-renderer-accessibility"; }` |
| Other apps | Work if they support screen readers. If not, Linux Buddy says that it only sees the screen. |

For this, Linux Buddy switches on the interface that screen readers use, for all apps. You can stop the reading in the settings, under "Privacy". The interface itself stays on until you run `gsettings set org.gnome.desktop.interface toolkit-accessibility false`.

An answer that needs the whole page starts a little later. With Claude Sonnet it costs about one to three cents more, and up to about 20 cents if Claude reads several parts of a very long page. All other answers cost the same as before.

## How you like your answers

Say it once, for example "shorter answers from now on" or "use simpler words". Linux Buddy keeps it, also after a restart, until you say something else. You can read, change and delete it in the settings.

## Text and next questions

While Linux Buddy speaks, the sentence also appears at the bottom of the screen. You can switch that off in the settings. After an answer, it may offer up to three questions. Click one to ask it.

## When it listens

The icon in the top bar is orange while the microphone is on. Linux Buddy stops listening when you let go of the first key, in any order. The keys also work while the calendar or another menu of GNOME is open. If your keys are not held, for example because you started it with a command, it stops after ten seconds of silence.

## Dictation

Hold Ctrl+Alt+V, speak, and let go. The text appears where your cursor is, in any app. One dictation can last up to three minutes. With offline speech it costs nothing and nothing leaves your computer. Dictation never presses Enter, so you always send or run the text yourself.

## Drawings

Linux Buddy draws while it speaks:

- **On your screen,** when you ask about something you see: "Which of these buttons do I need?" The marks disappear a few seconds after the answer.
- **On a picture board,** when you ask how something works: "How does a heat pump work?" The picture builds up step by step and stays open. The board is made of glass, white or dark like your desktop. Drag it by its title, and close it with the ×, or with a short tap on the key you hold to ask. You can ask follow-up questions about it.

## Test every feature

At the end of the settings, "Test every feature…" goes through speech, pictures of the screen, arrow, marks, captions, picture board, guided steps and dictation in about three minutes. It gives you a text with results and times to copy. If you agree, it also asks Claude a few questions about a made-up picture, for about $0.10. That compares the chosen model with Haiku, which is faster and cheaper. The test keeps no recordings or pictures, and its text contains nothing from your screen.

## Automatic test

`nix run .#automatic-test` tests every feature without you, in a second desktop that nobody sees. See [docs/automatic-test.md](docs/automatic-test.md).

## Update

Get the new version, run `nix-env -f . -i` again, then log out and log in.

## Speech

By default, listening and speaking happen on your computer and cost nothing. German and English were tested. The voice knows 31 languages, but Norwegian is not one of them.

As an alternative you can choose AssemblyAI and ElevenLabs in the window, with your own paid keys. That also needs `elevenlabs_voice = "<voice ID>"` in `~/.config/linux-buddy/config.toml` and a restart of the app. The app never switches to the paid services by itself.

## What leaves your computer

With each question, the text of the question, the last six questions and answers, a picture of each screen, the position of the mouse and a close-up of what you circled go to Claude. If you have told Linux Buddy how you like your answers, that goes along as well. During a guide, the earlier steps go along too, and a new picture follows after each click at the arrow. If the answer is not on the screen, Claude also gets the text of the window you are using, including the parts you can't see at the moment. That can be a web page, a document or an email. Passwords in password fields are left out. You can switch this off in the settings. Your voice stays here, unless you choose the paid speech services. Screenshots are deleted from the disk as soon as they are read.

## Commands

| Command | What it does |
| --- | --- |
| `linux-buddy --background` | Starts without a window, for example at login |
| `linux-buddy ask "Where are the settings?"` | Asks in writing |
| `linux-buddy listen toggle` | Starts or stops listening, for keys that your desktop manages itself |
| `linux-buddy dictate toggle` | Starts or stops dictation, for keys that your desktop manages itself |
| `linux-buddy cancel` | Stops the current answer and closes the picture board |
| `linux-buddy quit` | Closes the app |

`~/.config/linux-buddy/config.toml` also accepts `claude_model` (default `claude-sonnet-5-6`), `offline_voice` (0 to 9), `speaking_speed`, `captions`, `whole_pages`, `answer_language`, `answer_style`, `monthly_limit`, `history`, `[look]`, `shortcut` and `dictation_shortcut`. Most of them are in the settings of the window.

The usage is counted in `~/.local/share/linux-buddy/usage.toml`, and the last 300 questions and answers are in `history.json` beside it. Both stay on your computer. Dictated text is never stored.

## Develop

[`CONTRIBUTING.md`](CONTRIBUTING.md) describes how to work on Linux Buddy. What changed in each version is in the [changelog](CHANGELOG.md).

## License

No license has been chosen for this project yet. Parts adapted from other projects are listed in [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md).
