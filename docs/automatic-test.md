# Automatic test

Tests every feature of Linux Buddy without a person, on the real computer and with the real Claude.

```sh
nix run .#automatic-test -- --output ~/linux-buddy-test
```

Without flakes: `$(nix-build -A automatic-test)/bin/linux-buddy-automatic-test --output ~/linux-buddy-test`

It takes about six minutes and costs about $0.30 in Claude credit. It stops asking at about $1.40, whatever happens. The exit code is 0 if everything works.

## What it does

The test starts a complete second GNOME desktop that has no screen. That desktop has its own message bus, sound server, home folder, mouse and keyboard. Its microphone hears sentences that the voice of Linux Buddy has spoken before, and its loudspeaker only records. Behind the arrow lies a made-up settings window (`data/test-screen.png`). It opens another page (`tests/automatic/next-screen.png`) when the test clicks there.

It then goes through these parts: question by voice, arrow, voice, suggested question, step by step with a click during the voice, German and a short follow-up question, circling, picture board, letting go of the keys in every order, stopping after a silence, typed question, reading a whole page, stopping, dictation into another app, also with an open menu, answer style, hiding, history, usage and settings. At the end it asks Claude the same questions with other models and smaller pictures, to see what would be faster or cheaper.

## What it touches

| | |
| --- | --- |
| Claude key | Linux Buddy reads it from the keyring by itself, as always. The test never sees or prints it. `LINUX_BUDDY_KEYRING_BUS` tells the app where the keyring is, and with it the app refuses to save keys. |
| Speech models | Read from `~/.local/share/linux-buddy/models` |
| Output folder | Gets `report.txt`, `answers.json` with the complete answers, pictures of the invisible desktop, and two logs |
| `/tmp` | A folder for the time of the test, deleted at the end |
| Settings, history, usage, screen, mouse, sound | Not touched. Its costs are therefore missing on the Usage page, but not on Anthropic's bill. |

## Voice and drawings

The voice and the drawings should be in sync. The voice also starts early: it reads the beginning of a long first sentence, up to a comma, while it still prepares the rest. That has three risks.

| Risk | How Linux Buddy prevents it | What the test checks |
| --- | --- | --- |
| A pause at the comma, because the rest isn't ready | It estimates from the beginning how long the rest takes, and starts later if necessary | No pause at a comma is longer than 0.25 s |
| Drawings too early or too late | A drawing waits for the voice, and appears at the word that it is labelled with. Drawings without such a word are spread over the sentence. If Claude writes a drawing down behind its sentence, it still appears at its word, or at once if the voice is already past it. | It listens to the recorded voice and compares each word with when its drawing appeared. More than 1 s apart is a mistake, and so is an answer in which there is nothing to compare. |
| Claude begins with words that say little, so the answer only seems fast | The instructions ask for a first sentence that already answers | No answer begins with words like “Sure” |

The arrow and an empty picture board are the exception: they appear before the voice, so that you can act at once.

## What only a person can judge

- whether a long first sentence still has a natural melody, because the parts before and after the comma are spoken separately: listen for a voice that drops at the comma as if the sentence ended there, or that begins anew behind it
- whether the voice sounds pleasant, and whether the real loudspeaker is loud enough
- whether the real microphone understands you in your room
- whether the real keys work together with your other shortcuts and extensions
- whether the drawings look good (the pictures help)
- whether the arrow moves smoothly on your screen

## Trying the test itself

Development builds accept a stand-in for Claude, which costs nothing: start `tests/automatic/pretend_claude.py`, and add `--pretend http://127.0.0.1:8765`.
