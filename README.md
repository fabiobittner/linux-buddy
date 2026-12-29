# Lucilius Jr.

An on-screen helper for Linux: hold a key, ask out loud, hear the answer, and watch an arrow fly to the right button. For GNOME 48 to 51 on Wayland. Based on the open-source [Clicky](https://github.com/farzaa/clicky) for macOS, but not an official HeyClicky product.

It is named after Lucilius Junior, the friend to whom Seneca wrote his letters about learning and thinking for yourself. Like Seneca in each letter, he greets you with "salutem" the first time and says "Vale" when you quit.

## Install

| System | Install or update | Remove |
| --- | --- | --- |
| NixOS | `nix-env -f . -i` in this folder | `nix-env -e lucilius` |
| Debian 13, Ubuntu 26.04 or newer | `sudo apt install ./lucilius_*.deb` | `sudo apt remove lucilius` |
| Fedora 44 or newer | `sudo dnf install ./lucilius-*.rpm` | `sudo dnf remove lucilius` |

Then log out and log in again. The `.deb` and `.rpm` files, for Intel and AMD processors, come with each [release](https://gitlab.com/fabio-totti-05/linux-buddy/-/releases) from 0.6.0 on. The history and the speech models stay in `~/.local/share/lucilius` until you delete that folder.

**From Linux Buddy:** that was the name up to version 0.5. Quit it and remove it before you install Lucilius Jr. With flakes, just rebuild, then log out and log in again. Lucilius Jr. takes over your settings, history, speech models and API keys. GNOME asks once more for the keys to hold and for screenshots.

With flakes, import `lucilius.nixosModules.default`. Don't let the input follow your own nixpkgs, because the app needs the version of the speech library in `flake.lock`.

## Set up

Open "Lucilius Jr." and follow the steps at the top of the settings. You need a [Claude API key](https://platform.claude.com), which is stored in your keyring, and 620 MB for the speech models.

## Use

- **Ask:** hold Ctrl+Alt+Space, speak, and let go. A short tap stops the answer or a guide, and closes the picture board.
- **Dictate:** hold Ctrl+Alt+V, speak for up to three minutes, and let go. The text appears at your cursor. Lucilius Jr. never presses Enter.
- **Circle** something with the mouse while you ask, and Claude gets a close-up of it.
- **Whole pages:** if the answer isn't on the screen, Lucilius Jr. reads the text of the page without scrolling it, and tells you where to look. Quit and reopen Brave, Chrome or Chromium once after you install Lucilius Jr., because they only notice at their start that they may share their pages.
- **Scrolling:** if you need to see something further up or down, Lucilius Jr. asks you to scroll. When you stop, it looks again by itself and goes on.
- **Step by step:** say "Guide me through it". Lucilius Jr. reads a long page first and plans the steps. Then it waits until you have clicked, typed, pressed a key or scrolled, and goes on by itself, up to 15 times. If a page is still loading, it looks again once it is there.
- **Drawings:** Lucilius Jr. marks things on your screen, or explains how something works on a picture board.
- **Your style:** say "shorter answers from now on", and it stays that way.

The menu of the icon in the top bar has your last three questions with their answers, the settings with a test of every feature, the usage with a monthly limit, and Quit. Closing the settings doesn't quit the app. While Lucilius Jr. speaks, bars move in that icon like a voice. While the microphone is on, it is orange, and the arrow is red for a question and green for a dictation. With "Reduced Motion" in the accessibility settings of GNOME, nothing runs, flies or jumps.

`lucilius --help` lists the commands, for example to ask in writing or to use keys that your desktop manages.

## Privacy and cost

- **Sent to Claude with each question:** your question, the last six questions and answers, a picture of each screen, the position of the mouse, what you circled, and how you like your answers. During a guide, a new picture follows after each step, also after you have typed something. If Lucilius Jr. asked you to scroll, one follows when you stop.
- **Sent only if the answer isn't on the screen:** all text of the window you are using, for example a web page or an email, but not password fields. You can switch this off in the settings. It uses GNOME's interface for screen readers, which stays on until you run `gsettings set org.gnome.desktop.interface toolkit-accessibility false`.
- **Never seen by Lucilius Jr.:** which keys you press. During a guide, it only notices that you pressed one.
- **Stays on your computer:** your voice, dictated text, the history and the usage. Screenshots are deleted as soon as they are read, and dictated text is never stored.
- **Cost:** you pay Claude through your own key, an estimated $0.01 per question with Claude Sonnet. Each step of a guide, and each look after scrolling, counts as a question. Reading a whole page adds one to three cents, and up to about 20 cents if it is very long. Speech is free.

Speech was tested in German and English. The voice knows 31 languages, but not Norwegian. If you choose AssemblyAI and ElevenLabs instead, your voice and the answers go to them, and you pay them with your own keys. That also needs `elevenlabs_voice = "<voice ID>"` in `~/.config/lucilius/config.toml` and a restart.

## More

[Missing features](FEATURES.md) · [Contributing](CONTRIBUTING.md) · [Changelog](CHANGELOG.md)

## License

Copyright (C) 2026 Fabio Bittner

Lucilius Jr. is free software: you can redistribute it and/or modify it under the terms of the [GNU General Public License](LICENSE) as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version. It comes without any warranty.

The parts from other projects keep their own licenses, see the [third-party notices](THIRD_PARTY_NOTICES.md). [`REUSE.toml`](REUSE.toml) says which license applies to which file, following the [REUSE](https://reuse.software) specification.
