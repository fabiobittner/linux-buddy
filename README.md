# Linux Buddy

An on-screen helper for Linux: hold a key, ask out loud, hear the answer, and watch an arrow fly to the right button. It is based on the idea and the open-source code of [Clicky](https://github.com/farzaa/clicky) for macOS, and it is not an official HeyClicky product. "Linux Buddy" is a working name.

## Status

For GNOME 48 to 51 on Wayland. Other desktops follow, see the [plan](docs/plan.md).

## Install on NixOS

In a terminal, in this folder:

```sh
nix-env -f . -i
```

The first time, this takes several minutes because the app is compiled. Then log out and log in again, so that GNOME finds the extension that draws the arrow.

With flakes, add this repository as an input and import `linux-buddy.nixosModules.default` instead. Do not let the input follow your own nixpkgs: the app needs the exact version of the speech library that `flake.lock` names.

To remove it, run `nix-env -e linux-buddy` and delete `~/.local/share/linux-buddy`.

## Set up

Open "Linux Buddy" from the app overview and go through the window from top to bottom:

1. **Offline speech:** download the speech models once (620 MB).
2. **Claude API key:** create one at [platform.claude.com](https://platform.claude.com) and paste it. It is stored in your keyring.
3. **Screenshots:** allow them.
4. **Key to hold:** accept Ctrl+Alt+Space or choose another key.

Then hold the key in any app, ask your question, and let go. You can close the window. The app keeps running until you run `linux-buddy quit` or log out.

## Drawings

Linux Buddy draws while it speaks:

- **On your screen,** when you ask about something you see: "Which of these buttons do I need?" The marks disappear a few seconds after the answer.
- **On a picture board,** when you ask how something works: "How does a heat pump work?" The picture builds up step by step and stays open. Drag it by its title, and close it with the ×, or with a short tap on the key you hold to ask. You can ask follow-up questions about it.

## Update

Get the new version, run `nix-env -f . -i` again, then log out and log in.

## Speech

By default, listening and speaking happen on your computer and cost nothing. German and English were tested. The voice knows 31 languages, but Norwegian is not one of them.

As an alternative you can choose AssemblyAI and ElevenLabs in the window, with your own paid keys. That also needs `elevenlabs_voice = "<voice ID>"` in `~/.config/linux-buddy/config.toml` and a restart of the app. The app never switches to the paid services by itself.

## What leaves your computer

With each question, the text of the question, the last six questions and answers, and a picture of each screen go to Claude. Your voice stays here, unless you choose the paid speech services. Screenshots are deleted from the disk as soon as they are read.

## Commands

| Command | What it does |
| --- | --- |
| `linux-buddy --background` | Starts without a window, for example at login |
| `linux-buddy ask "Where are the settings?"` | Asks in writing |
| `linux-buddy listen toggle` | Starts or stops listening, for keys that your desktop manages itself |
| `linux-buddy cancel` | Stops the current answer and closes the picture board |
| `linux-buddy quit` | Closes the app |

`~/.config/linux-buddy/config.toml` also accepts `claude_model` (default `claude-sonnet-5-6`), `offline_voice` (0 to 9) and `shortcut`.

## Develop

```sh
nix develop
cargo test
cargo clippy --all-targets -- -D warnings
cargo deny check
```

The test with the real speech models is described in [`tests/offline_speech.rs`](tests/offline_speech.rs). The earlier desktop test app is in [`prototypes/gnome-probe`](prototypes/gnome-probe).

## License

No license has been chosen for this project yet. Parts adapted from other projects are listed in [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md).
