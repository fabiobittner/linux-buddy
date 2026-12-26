# Buddy Probe

A small test app for GNOME on Wayland (GNOME 48 to 51). It checks what Clicky for Linux needs from the desktop: drawing over the screen, a hold-to-talk key, screenshots and a screen stream.

It contains no AI, uses no network and needs no root rights.

## Try it

1. Unpack the archive and run `./install.sh` in a terminal.
2. Log out and log in again. GNOME on Wayland only loads new extensions at login.
3. Open **Buddy Probe** from your apps and follow the five steps. It takes about three minutes.
4. At the end, press **Copy results** and paste them into the chat.

On NixOS, `install.sh` builds a wrapped copy with `nix-build`, using your `<nixpkgs>` channel.

## What it does on your computer

- Installs an extension, an app entry and the program under `~/.local/share`.
- Switches the extension on during step 1, and off again when you close the app.
- Takes two screenshots and deletes them at once, without reading the picture.
- Opens a screen stream twice and closes it immediately. No image is read.

`./uninstall.sh` removes the files. GNOME keeps the permissions and shortcut you accepted until you remove them in Settings, under Apps.

This is a prototype. While the extension is on, any program you run can ask it where the pointer is.
