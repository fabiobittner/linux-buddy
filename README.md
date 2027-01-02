# Cresco

An on-screen helper for Linux: hold a key, ask out loud, hear the answer, and
watch an arrow fly to the right button. For GNOME 48 to 51 on Wayland. Based on
the open-source [Clicky](https://github.com/farzaa/clicky) for macOS, but not an
official HeyClicky product.

> *Cresco* is Latin and Italian for "I grow". It is the first word of Seneca's
> [letter 34](https://romanletters.org/letters/seneca/34) to his friend
> Lucilius, written out of joy at how far Lucilius had come. Cresco should help
> you in the same way: to understand things yourself. Like Seneca in his
> letters, it greets you with "salutem" the first time, and says "Vale" when you
> quit.

## Install

- **NixOS:** add Cresco to your flake.

  <details>
  <summary>Example</summary>

  Add the three parts with `cresco` to the `flake.nix` of your system, and
  rebuild:

  ```nix
  {
    inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    inputs.cresco.url = "github:fabiobittner/cresco";

    outputs = { nixpkgs, cresco, ... }: {
      nixosConfigurations.my-computer = nixpkgs.lib.nixosSystem {
        modules = [
          ./configuration.nix
          cresco.nixosModules.default
        ];
      };
    };
  }
  ```

  To update, run `nix flake update cresco` and rebuild. To remove the app,
  delete the three parts. Don't let the input follow your own nixpkgs, because
  the app needs the version of the speech library in `flake.lock`.

  </details>

- **Debian 13, Ubuntu 26.04 or newer:** install or update with
  `sudo apt install ./cresco_*.deb`, and remove with `sudo apt remove cresco`.
- **Fedora 44 or newer:** install or update with
  `sudo dnf install ./cresco-*.rpm`, and remove with `sudo dnf remove cresco`.

Then log out and log in again. The `.deb` and `.rpm` files, for Intel and AMD
processors, come with each
[release](https://github.com/fabiobittner/cresco/releases) from 0.6.0 on. The
history and the speech models stay in `~/.local/share/cresco` until you delete
that folder.

### Coming from Linux Buddy

Cresco is the new name of Linux Buddy. Quit Linux Buddy before you install
Cresco, and remove the old package. On NixOS, replace `linux-buddy` with
`cresco` in the three parts of your flake, and the address with the one above.
Log out and log in again, open Cresco once, and allow the keys and screenshots.
Your settings, history, speech models and API keys move by themselves. Scripts
of your own need the new command `cresco`.

## Set up

Open "Cresco" and follow the steps at the top of the settings. They lead you to
an account with Anthropic, to credit, and to a
[Claude API key](https://platform.claude.com/keys/api-keys), which Cresco checks
and stores in your keyring. Credit starts at $5, and the Claude plans Max, Ultra
and Team include some each month. The speech models need 620 MB.

## Use

- **Ask:** hold Ctrl+Alt+Space, speak, and let go. A short tap stops the answer
  or a guide, and closes the picture board.
- **Type:** press Ctrl+Alt+A, or choose "Type a question…" in the menu of the
  top bar icon, for example in a library or a meeting. The answer appears only
  as text. With the loudspeaker button next to the question, it is also read
  aloud, until you switch that off again.
- **Dictate:** hold Ctrl+Alt+V, speak for up to three minutes, and let go. The
  text appears at your cursor. Cresco never presses Enter.
- **Circle** something with the mouse while you ask, and Claude gets a close-up
  of it.
- **Whole pages:** if the answer isn't on the screen, Cresco reads the text of
  the page without scrolling it, and tells you where to look. Quit and reopen
  Brave, Chrome or Chromium once after you install Cresco, because they only
  notice at their start that they may share their pages.
- **Scrolling:** if you need to see something further up or down, Cresco asks
  you to scroll. When you stop, it looks again by itself and goes on.
- **Step by step:** say "Guide me through it". Cresco reads a long page first
  and plans the steps. Then it waits until you have clicked, typed, pressed a
  key or scrolled, and goes on by itself, up to 15 times. If a page is still
  loading, or a command in a terminal is still running, it looks again once that
  is done.
- **Commands:** a command that you have to type stays on a card close to your
  text cursor until you have typed it. You can copy it if it has only one line,
  drag the card away or close it. The menu in the top bar shows it again.
- **Drawings:** Cresco marks things on your screen, or explains how something
  works on a picture board. The marks and the arrow stay on their target while
  you scroll up or down or move the window. If the page changes too much to
  follow it, they go away.
- **Your style:** say "shorter answers from now on", and it stays that way.

The menu of the icon in the top bar has your last three questions with their
answers, the settings with a test of every feature, the usage with a monthly
limit, and Quit. Closing the settings doesn't quit the app. While Cresco speaks,
bars move in that icon like a voice. While the microphone is on, it is orange,
and the arrow becomes an orange sound wave that moves with your voice. While
Cresco thinks, the arrow becomes a spinning ring. With "Reduced Motion" in the
accessibility settings of GNOME, nothing runs, flies or jumps.

`cresco --help` lists the commands, for example to ask in writing or to use keys
that your desktop manages.

## Privacy and cost

- **Sent to Claude with each question:** your question, the last six questions
  and answers, a picture of each screen, the position of the mouse, what you
  circled, and how you like your answers. During a guide, a new picture follows
  after each step, also after you have typed something. If Cresco asked you to
  scroll, one follows when you stop.
- **Sent only if the answer isn't on the screen:** all text of the window you
  are using, for example a web page or an email, but not password fields. You
  can switch this off in the settings. It uses GNOME's interface for screen
  readers, which stays on until you run
  `gsettings set org.gnome.desktop.interface toolkit-accessibility false`.
- **Never seen by Cresco:** which keys you press. During a guide, it only
  notices that you pressed one.
- **Stays on your computer:** your voice, dictated text, the history and the
  usage. Screenshots are deleted as soon as they are read, and dictated text is
  never stored.
- **Cost:** you pay Claude through your own key, an estimated $0.01 per question
  with Claude Sonnet. Each step of a guide, and each look after scrolling,
  counts as a question. Reading a whole page adds one to three cents, and up to
  about 20 cents if it is very long. Speech is free.

Speech was tested in German and English. The voice knows 31 languages, but not
Norwegian. If you choose AssemblyAI and ElevenLabs instead, your voice and the
answers go to them, and you pay them with your own keys. That also needs
`elevenlabs_voice = "<voice ID>"` in `~/.config/cresco/config.toml` and a
restart.

## More

[Missing features](FEATURES.md) · [Contributing](CONTRIBUTING.md) ·
[Changelog](CHANGELOG.md)

## License

Copyright (C) 2026 Fabio Bittner

Cresco is free software: you can redistribute it and/or modify it under the
terms of the [GNU General Public License](LICENSE) as published by the Free
Software Foundation, either version 3 of the License, or (at your option) any
later version. It comes without any warranty.

The parts from other projects keep their own licenses, see the
[third-party notices](THIRD_PARTY_NOTICES.md). [`REUSE.toml`](REUSE.toml) says
which license applies to which file, following the
[REUSE](https://reuse.software) specification.
