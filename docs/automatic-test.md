# Automatic test

Tests every feature without a person, with the real Claude, in a second GNOME
desktop that nobody sees.

```sh
nix run .#automatic-test -- --output ~/linux-buddy-test
```

Without flakes:

```sh
$(nix-build -A automatic-test)/bin/linux-buddy-automatic-test \
  --output ~/linux-buddy-test
```

It takes about six minutes and costs about
$0.30. It stops asking Claude at about $1.40. The output folder gets
`report.txt`, `answers.json`, pictures and logs, and the exit code is 0 if
everything works.

Your settings, history, screen, mouse and sound are not touched. The app reads
the Claude key from your keyring, and the speech models from
`~/.local/share/linux-buddy/models`. The cost doesn't show on the Usage page.

To test for free, start `tests/automatic/pretend_claude.py`, a stand-in for
Claude, and add `--pretend http://127.0.0.1:8765`. This needs a development
build.

## Voice and drawings

They should be in sync, although the voice starts before the rest of a long
first sentence is ready.

- **Pause at the first comma**
  - Prevention: starts later if the rest would not be ready
  - Check: no pause there over 0.25 s
- **Drawing too early or too late**
  - Prevention: appears at the word it is labelled with. Without such a word,
    drawings are spread over the sentence. If Claude writes one down late, it
    appears at its word, or at once if the voice is past it.
  - Check: at most 1 s from its word in the recorded voice. Having nothing to
    compare is a mistake, too.
- **Empty first words, so the answer only seems fast**
  - Prevention: Claude is told to answer in the first sentence
  - Check: no answer begins with words like "Sure"

The arrow and an empty picture board come before the voice on purpose.

## What only a person can judge

- **Voice:** does it sound natural, also across the first comma?
- **Look:** are the drawings good, and does the arrow move smoothly?
- **Your computer:** do the microphone, the loudspeaker and the keys work with
  your room and your other shortcuts?
