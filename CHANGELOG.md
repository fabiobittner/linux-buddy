# Changelog

Release notes, newest first. Each entry is identical to the notes of the
corresponding
[GitHub Release](https://github.com/fabiobittner/cresco/releases), which
exist from the version after 0.5.0 on.

## 0.6.0 · Cresco, with guides that follow along

Linux Buddy is now called Cresco. Guides notice each step that you finish, and
questions can go beyond what is on the screen.

- Coming from Linux Buddy: quit it and remove its package before you install
  Cresco. Then log out and in, open Cresco once, and allow the keys and
  screenshots again. Your settings, history, speech models and API keys move by
  themselves. NixOS needs [changes in your flake](
  https://github.com/fabiobittner/cresco#coming-from-linux-buddy), and your own
  scripts need the new command `cresco`.
- Packages for Debian, Ubuntu and Fedora
- Guides read long pages first, and go on after you click, type, scroll or press
  a key, or when a page has loaded or a command has finished
- Whole pages: if the answer isn't on the screen, Claude can ask for the text of
  the window, which you can switch off
- Circle something with the mouse while you ask about it
- Commands stay on a card until you have typed them
- Drawings keep up with the voice, stay on their target while you scroll, and no
  longer cover the text they explain
- Claude remembers how you like your answers
- New look: a smaller arrow in the accent color of your desktop, which becomes a
  sound wave while it listens and a ring while it thinks, and a new icon. The
  settings for its color and shape are gone.
- A menu in the top bar with your last questions replaces the main window
- Voices with names that say how they sound
- "Reduced Motion" in GNOME is respected, and the arrow no longer uses red and
  green, which look the same to many colorblind people
- The voice starts sooner, and idle speech models leave the memory after ten
  minutes
- A question right after a tap that stops an answer is no longer lost
- Security updates for zbus, which connects Cresco to the desktop
- Free software under the GPL 3.0 or later

[0.5.0...0.6.0](
https://github.com/fabiobittner/cresco/compare/693c689...0.6.0)

## 0.5.0 · Quicker steps and an icon in the top bar

Guided steps no longer make you wait, and Linux Buddy is out of your way while
you don't use it.

- Guided steps are faster, and a click counts while the voice is still speaking
- The arrow hides while it is not in use, unless you want to see it always
- Icon in the top bar with the current state and a menu
- "Test every feature…" in the settings, which measures all waiting times

[0.4.0...0.5.0](
https://gitlab.com/fabio-totti-05/linux-buddy/-/compare/3f83204...693c689)

## 0.4.0 · History, usage and your own look

The window shows what you asked and what it cost, and you choose how the arrow
looks.

- History of your questions, usage and a monthly limit
- Color, size and shape of the arrow
- Status check that says what is missing

[0.3.0...0.4.0](
https://gitlab.com/fabio-totti-05/linux-buddy/-/compare/f21e9c6...3f83204)

## 0.3.0 · Step by step, with captions and dictation

Linux Buddy leads you through a task and waits for you at each step.

- Guided steps that wait for your click
- Captions, and up to three next questions to click on
- Dictation into any app
- Main window with the settings

[0.2.0...0.3.0](
https://gitlab.com/fabio-totti-05/linux-buddy/-/compare/9c6087a...f21e9c6)

## 0.2.0 · Drawings and a picture board

Answers are easier to follow, because Linux Buddy draws while it speaks.

- Drawings on the screen, in step with the voice
- Picture board with diagrams for questions about how something works

[0.1.0...0.2.0](
https://gitlab.com/fabio-totti-05/linux-buddy/-/compare/8ef3426...9c6087a)

## 0.1.0 · Ask out loud

The first version, for GNOME on Wayland and for NixOS.

- Hold a key, ask out loud about your screen, hear the answer and see an arrow
  at the right spot
- Free offline speech, with AssemblyAI and ElevenLabs as an alternative
