"""Tests every feature of Cresco without a person, in a desktop that nobody sees.

Recorded speech is the microphone, and the mouse and the keyboard are simulated. Writes
a report and pictures of the invisible desktop. See docs/automatic-test.md.
"""

import argparse
import array
import itertools
import json
import math
import os
import re
import shutil
import subprocess
import sys
import time
import tomllib
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

from desktop import HERE, Desktop, Problem, stored, wait_until

CTRL, ALT, SPACE, LETTER_A, LETTER_V = 0xFFE3, 0xFFE9, 0x20, 0x61, 0x76
TAB, ENTER, ESCAPE = 0xFF09, 0xFF0D, 0xFF1B
KEY_NAMES = {CTRL: "Ctrl", ALT: "Alt", SPACE: "Space", LETTER_V: "V"}
TALK, DICTATE = (CTRL, ALT, SPACE), (CTRL, ALT, LETTER_V)
TYPE = (CTRL, ALT, LETTER_A)
# Dollars for everything that goes through the app.
LIMIT = 1.0
SPEECH = {
    "volume": ("en", "Where do I change the sound volume?"),
    "guide": ("en", "Run me through it. How do I connect my Bluetooth headphones?"),
    "german": ("de", "Wo kann ich einen Drucker einrichten?"),
    "short": ("de", "Und Bluetooth?"),
    "circle": ("en", "What is this for?"),
    "board": ("en", "Show me how a heat pump works."),
    "style": ("en", "From now on, please give me shorter answers."),
    "dictation": ("en", "This is a test of the dictation."),
}
# Rows of the made-up settings window: left, top, right, bottom.
ROWS = {
    "volume": (372, 436, 688, 486),
    "guide": (372, 312, 688, 362),
    "german": (372, 622, 688, 672),
    "short": (372, 312, 688, 362),
}
SUSPEND_ROW = (760, 510, 1501, 575)
OTHER_ROWS = ("battery level", "power mode", "dim screen", "battery percentage")
# Left and top of each paragraph on a made-up page, and its lines.
PARAGRAPHS = (
    (
        (660, 400),
        "The boxes are too small because Claude only estimates where they go.",
        "Nothing is wrong with the scaling, and nothing moves while you scroll.",
        "Moving their edges behind the words that they cut through should help,",
        "mostly where the lines are close.",
    ),
    (
        (660, 504),
        "May the labels move? At the moment each of them goes below its box,",
        "and covers what stands there. To keep everything readable, they could",
        "look for a free place beside the box, and above it if there is none.",
        "The lines stay where they are.",
    ),
    (
        (660, 608),
        "Yes: every label looks for a place where it hides nothing.",
        "No: they stay below the box, and hide a part of the next paragraph.",
    ),
)
LINE_HEIGHT = 23
# Words that say nothing. The voice would start with them and only seem fast.
FILLER = re.compile(
    r"(sure|of course|okay|ok|great|good question|let me|klar|gerne|natürlich|"
    r"gute frage)\b",
    re.IGNORECASE,
)
# Seconds. A drawing may be this far from its word, and the voice may pause this long at
# a comma.
MAX_DISTANCE = 1.0
MAX_PAUSE = 0.25
GERMAN = re.compile(
    r"\b(der|die|das|du|dort|klick|klicke|hier|links|auf|und|kannst)\b", re.IGNORECASE
)


def words(text):
    return re.findall(r"\w+", text.lower())


def likeness(expected, heard):
    found = sum(word in words(heard) for word in words(expected))
    return round(100 * found / max(1, len(words(expected))))


def spoken(answer):
    """The answer without its tags."""
    answer = re.sub(r"\[COMMAND\].*?\[/COMMAND\]", " ", answer, flags=re.DOTALL)
    return " ".join(re.sub(r"\[[A-Z]+(:[^\]]*)?\]", " ", answer).split())


def words_of_drawings(answer):
    """The labels of drawings, each with the word that is heard, or None if no
    sentence nearby has it.

    Claude should write a drawing before its sentence, but sometimes writes it
    behind."""
    # Texts and groups of drawings in turn.
    pieces = re.split(r"((?:\[(?:DRAW|BOARD):[^\]]*\]\s*)+)", answer)
    for before, tags, after in zip(pieces[::2], pieces[1::2], pieces[2::2]):
        own = re.split(r"(?<=[.!?])\s", spoken(after))[0]
        nearby = words(own) + words(spoken(before))
        for label in re.findall(r"\[DRAW:(?:[^|\]]*\|){3}([^|\]]+)\|", tags):
            parts = words(label)
            useful = (
                parts if len(parts) == 1 else [part for part in parts if len(part) >= 4]
            )
            yield label, next((part for part in useful if part in nearby), None)


def middle(row):
    return (row[0] + row[2]) / 2, (row[1] + row[3]) / 2


class Test:
    def __init__(self, desktop, app, pretend):
        self.desktop = desktop
        self.app = app
        self.pretend = pretend
        self.lines = []
        self.failures = 0
        self.seen_answers = 0
        self.answers = []
        self.speech = desktop.folder / "speech"

    # Reporting

    def say(self, text):
        print(text, flush=True)
        self.lines.append(text)

    def check(self, name, is_right, detail=""):
        self.failures += not is_right
        self.say(
            f"{'OK  ' if is_right else 'FAIL'} {name}{': ' if detail else ''}{detail}"
        )

    def step(self, name, action, is_last=False):
        """Runs one part. A problem in it does not stop the others."""
        self.say(f"\n{name}")
        try:
            action()
        except (
            Problem,
            OSError,
            subprocess.SubprocessError,
            KeyError,
            ValueError,
        ) as problem:
            self.check(name, False, f"{type(problem).__name__}: {problem}")
            self.desktop.picture(f"problem-{len(self.lines)}")
            for reason in re.findall(r"WARN cresco::session: (.*)", self.app_log())[
                -1:
            ]:
                self.say(f"     Cresco says: {reason}")
            for entry in self.history()[self.seen_answers :]:
                self.say(f"     meanwhile “{entry['question']}”, “{entry['answer']}”")
        # Calming it down would start it again.
        if not is_last:
            self.calm_down()

    # Using the app

    def command(self, *arguments):
        self.desktop.run([self.app, *arguments], self.app_environment())

    def app_environment(self):
        more = {"RUST_LOG": "warn,cresco=debug"}
        if self.pretend:
            more["ANTHROPIC_BASE_URL"] = self.pretend
        # Cresco reads its key itself. The test never sees it.
        more["CRESCO_KEYRING_BUS"] = self.keyring_bus
        return more

    def phase(self):
        return self.desktop.state().get("phase")

    def calm_down(self):
        self.command("cancel")
        try:
            wait_until(lambda: self.phase() == "idle", 10, "The end of the answer")
        except Problem as problem:
            self.say(f"     {problem}")
        self.seen_answers = len(self.history())
        self.desktop.evaluate(
            "test.extension()._closeBoard?.(); test.clearNotifications(); 1"
        )

    def history(self):
        try:
            return json.loads((self.desktop.data / "history.json").read_text())
        except (OSError, ValueError):
            return []

    def hold(self, keys, speech, during=None):
        """Holds the keys while the microphone hears the speech. Returns when they
        were let go."""
        self.desktop.evaluate(f"test.keys({list(keys)}, true); 1")
        time.sleep(0.4)
        file = next(self.speech.glob(f"{speech}-*.raw"))
        player = self.desktop.start(
            "speech",
            [
                "pw-cat",
                "--playback",
                "--raw",
                "--format",
                "s16",
                "--channels",
                "1",
                "--rate",
                file.stem.rsplit("-", 1)[1],
                "--target",
                "0",
                "-P",
                "{ node.name=asker }",
                str(file),
            ],
        )
        time.sleep(0.15)
        self.desktop.run(["pw-link", "asker:output_MONO", "fake-mic:input_MONO"])
        if during:
            during()
        player.wait(timeout=30)
        time.sleep(0.2)
        self.desktop.evaluate(f"test.keys({list(reversed(keys))}, false); 1")
        return time.monotonic()

    def next_answer(self, seconds=60):
        """Waits until the next answer is in the history."""

        def newest():
            entries = self.history()
            return entries if len(entries) > self.seen_answers else None

        entries = wait_until(newest, seconds, "The answer")
        self.seen_answers = len(entries)
        entry = max(entries, key=lambda entry: entry["id"])
        # With the tags, which the report leaves out.
        self.answers.append({"question": entry["question"], "answer": entry["answer"]})
        (self.desktop.output / "answers.json").write_text(
            json.dumps(self.answers, indent=2, ensure_ascii=False)
        )
        self.say(f"     heard “{entry['question']}”")
        self.say(f"     answered “{spoken(entry['answer'])}”")
        return entry

    def app_log(self):
        return re.sub(
            r"\x1b\[[0-9;]*m", "", (self.desktop.folder / "app.log").read_text()
        )

    def last_times(self):
        times = re.findall(r"answered: (.*)", self.app_log())
        return times[-1] if times else "no times"

    def arrow_at(self, row, seconds=30):
        """Waits until the arrow has arrived, which is when its label appears, and
        says where it points."""
        state = wait_until(
            lambda: (s := self.desktop.state()).get("isPointing") and s["label"] and s,
            seconds,
            "The arrow with its label",
        )
        x, y = state["target"]["x"], state["target"]["y"]
        left, top, right, bottom = row
        is_right = left <= x <= right and top <= y <= bottom
        return is_right, f"points at {x:.0f},{y:.0f}, “{state['label']}”"

    def ask_and_point(self, name, language="en"):
        self.hold(TALK, name)
        is_right, place = self.arrow_at(ROWS[name])
        self.check("Arrow", is_right, place)
        time.sleep(0.8)
        self.desktop.picture(name)
        entry = self.next_answer()
        question = SPEECH[name][1]
        self.check(
            "Speech recognition",
            likeness(question, entry["question"]) >= 60,
            f"{likeness(question, entry['question'])}% of the words",
        )
        self.check(
            "Language",
            f"[LANG:{language}]" in entry["answer"].replace(" ", ""),
            language,
        )
        self.say(f"     {self.last_times()}")
        return entry

    # The parts

    def test_start(self):
        wait_until(
            lambda: self.desktop.state().get("hasIcon"), 40, "The start of Cresco"
        )
        time.sleep(4)
        self.check("App, extension and top bar icon", True)
        self.command()
        time.sleep(2)
        self.desktop.picture("window-setup")
        # The window would lie on top of the made-up picture's place only by chance, so
        # it goes.
        self.close_windows()

    def test_question(self):
        recorder, recording = self.start_recording()
        # From here it has to turn. From below, it would fly the way it points anyway.
        self.desktop.evaluate("test.move(1300, 250); test.watchArrow(); 1")
        entry = self.ask_and_point("volume")
        seen = self.desktop.evaluate("test.arrowClock.stop(); test.arrow")
        self.check(
            "Arrow becomes a sound wave, a ring and an arrow again",
            seen["shapes"][-3:] == ["wave", "ring", "arrow"],
            ", ".join(seen["shapes"]),
        )
        self.check(
            "Sound wave moves with the voice",
            seen["loudest"] > 0.4,
            f"up to {seen['loudest']:.0%}",
        )
        self.check(
            "Arrow turns and grows in flight, and lands straight",
            seen["turned"] > 45
            and seen["grown"] > 1.2
            and self.desktop.state()["rotation"] == 0,
            f"{seen['turned']:.0f} degrees, {seen['grown']:.1f} times as large",
        )
        self.desktop.evaluate("test.move(960, 1000); 1")
        wait_until(lambda: self.phase() == "idle", 30, "The end")
        recorder.terminate()
        recorder.wait(timeout=5)
        self.check_voice(recording, spoken(entry["answer"]))
        time.sleep(0.5)
        state = self.desktop.state()
        if state["suggestions"]:
            suggestion = state["suggestions"][0]
            self.desktop.picture("suggestions")
            self.desktop.evaluate(
                f"test.click({suggestion['x']}, {suggestion['y']}); 1"
            )
            followed = self.next_answer()
            self.check("Suggested question", followed["question"] == suggestion["text"])
        else:
            self.say("     Claude suggested nothing this time")

    def start_recording(self):
        file = self.desktop.folder / "heard.raw"
        file.unlink(missing_ok=True)
        recorder = self.desktop.start(
            "recorder",
            [
                "pw-cat",
                "--record",
                "--raw",
                "--format",
                "s16",
                "--channels",
                "1",
                "--rate",
                "16000",
                "--target",
                "fake-speaker",
                "-P",
                "{ stream.capture.sink=true }",
                str(file),
            ],
        )
        return recorder, file

    def start_of(self, file):
        """When a running recording began. Its newest sample was heard just now."""

        def began():
            return time.monotonic() - file.stat().st_size / 2 / 16000

        wait_until(lambda: file.exists() and file.stat().st_size, 5, "The recording")
        earliest = began()
        for _ in range(50):
            time.sleep(0.01)
            earliest = min(earliest, began())
        return earliest

    def check_voice(self, file, answer):
        sound = array.array("h", file.read_bytes()[: file.stat().st_size // 2 * 2])
        piece = 1600
        loud = [
            math.sqrt(sum(s * s for s in sound[i : i + piece]) / piece) > 200
            for i in range(0, len(sound) - piece, piece)
        ]
        seconds = sum(loud) / 10
        # People speak about 2.5 words a second.
        expected = len(words(answer)) / 2.5
        self.check(
            "Voice",
            seconds > expected * 0.4,
            f"{seconds:.1f} s of sound for {len(words(answer))} words",
        )

    def test_guide(self):
        self.hold(TALK, "guide")
        is_right, place = self.arrow_at(ROWS["guide"])
        self.check("Arrow of the first step", is_right, place)
        wait_until(lambda: self.phase() == "speaking", 20, "The voice")
        x, y = middle(ROWS["guide"])
        # The window opens the page that was clicked, a moment later like a real one.
        self.desktop.evaluate(
            f"test.click({x}, {y}); test.later(300, () => "
            f"test.showPicture({json.dumps(str(self.next_page))})); 1"
        )
        clicked = time.monotonic()
        try:
            wait_until(
                lambda: self.phase() == "thinking", 10, "The reaction to the click"
            )
            reaction = time.monotonic() - clicked
            self.next_answer(10)
            self.check("Click during the voice counts", True)
            answer = self.next_answer()["answer"]
            self.desktop.picture("next-step")
            # The answer is only in the history once it was read out, so that moment
            # says nothing.
            times = self.last_times()
            voice = re.search(r"voice starts ([\d.]+)", times)
            if voice:
                self.say(
                    f"     next step heard {reaction + float(voice[1]):.1f} s after "
                    "the click"
                )
            self.say(f"     {times}")
            self.check(
                "Next step fits the new page", "headphones" in spoken(answer).lower()
            )
        finally:
            self.desktop.evaluate(f"test.showPicture({json.dumps(str(self.page))}); 1")

    def test_german(self):
        self.ask_and_point("german", "de")
        wait_until(lambda: self.phase() in ("idle", "waiting"), 30, "The end")
        self.hold(TALK, "short")
        entry = self.next_answer()
        self.check(
            "Short question stays in German",
            bool(GERMAN.search(spoken(entry["answer"]))),
        )

    def check_rest(self):
        """Waits until the arrow stands still, because it may still be on its way
        back to the mouse."""
        places = [self.desktop.state()["tip"]]

        def stands():
            time.sleep(0.2)
            places.append(self.desktop.state()["tip"])
            return places[-1] == places[-2]

        wait_until(stands, 5, "The way of the arrow to the mouse")
        x, y, _ = self.desktop.evaluate("global.get_pointer()")
        right, down = places[-1]["x"] - x, places[-1]["y"] - y
        self.check(
            "Arrow rests right beside the mouse",
            18 <= right <= 25 and 7 <= down <= 12,
            f"{right:.0f} to the right, {down:.0f} down",
        )

    def test_circle(self):
        x, y = middle(SUSPEND_ROW)
        half_width, half_height = (SUSPEND_ROW[2] - SUSPEND_ROW[0]) / 2 + 15, 42
        self.desktop.evaluate(f"test.move({x + half_width}, {y}); 1")

        def circle():
            self.check_rest()
            self.desktop.evaluate(
                f"test.circle({x}, {y}, {half_width}, {half_height}, 900); 1"
            )
            time.sleep(1)
            self.check("Tail follows the mouse", self.desktop.state()["hasTrail"])
            self.desktop.picture("circle")
            time.sleep(0.9)
            points = self.desktop.evaluate("test.extension()._trail.points.length")
            self.check(
                "Tail fades, but the circle is remembered",
                points > 20 and not self.desktop.state()["hasTrail"],
                f"{points} points",
            )

        self.hold(TALK, "circle", circle)
        entry = self.next_answer()
        answer = spoken(entry["answer"]).lower()
        others = [row for row in OTHER_ROWS if row in answer]
        self.check(
            "Claude knows what was circled",
            any(word in answer for word in ("suspend", "sleep")),
        )
        self.check(
            "Claude explains nothing else",
            not others,
            f"but also {', '.join(others)}" if others else "",
        )

    def test_board(self):
        self.desktop.evaluate("test.watchDrawings(); 1")
        recorder, recording = self.start_recording()
        self.hold(TALK, "board")
        wait_until(lambda: self.desktop.state()["hasBoard"], 40, "The picture board")
        recording_began = self.start_of(recording)
        wait_until(
            lambda: self.desktop.state()["isDrawing"], 30, "The arrow that draws"
        )
        self.desktop.picture("drawing")
        entry = self.next_answer(120)
        wait_until(lambda: self.phase() == "idle", 60, "The end")
        self.check_rest()
        recorder.terminate()
        recorder.wait(timeout=5)
        written = entry["answer"].count("[DRAW:")
        # The sheet also holds its dots and the labels.
        drawn = self.desktop.state()["drawings"]
        self.desktop.picture("board")
        self.check(
            "Picture board",
            written >= 5 and drawn > written,
            f"{written} drawings by Claude",
        )
        covered = self.desktop.evaluate("test.coveredLabels()")
        self.check(
            "Labels on the board don't cover each other",
            not covered,
            ", ".join(covered),
        )
        self.say(f"     {self.last_times()}")
        self.check_sync(entry["answer"], recording, recording_began)
        self.show_board_again(drawn)

    def test_marks(self):
        page = Image.new("RGB", (1920, 1200), "#1f1f1f")
        pen = ImageDraw.Draw(page)
        lines = []
        for (x, y), *texts in PARAGRAPHS:
            for i, text in enumerate(texts):
                line = (x, y + i * LINE_HEIGHT), text
                pen.text(*line, fill="#e0e0e0", font=ImageFont.load_default(17))
                lines.append(pen.textbbox(*line, font=ImageFont.load_default(17)))
        file = self.desktop.folder / "paragraphs.png"
        page.save(file)
        self.desktop.evaluate(f"test.showPicture({json.dumps(str(file))}); 1")
        try:
            self.command(
                "ask",
                "Draw a box with a label around each of the first two paragraphs, "
                "and say what they are about.",
            )
            marks = wait_until(
                lambda: (
                    len((m := self.desktop.evaluate("test.marks()"))["labels"]) >= 2
                    and not self.desktop.state()["isDrawing"]
                    and m
                ),
                60,
                "The boxes with their labels",
            )
            time.sleep(1)
            self.desktop.picture("marks")
            cut = [
                edge
                for left, top, right, bottom in marks["outlines"]
                for edge in (top, bottom)
                for x0, y0, x1, y1 in lines
                if x0 < right and x1 > left and y0 < edge < y1
            ]
            self.check("Boxes don't cut through lines", not cut, f"{cut or ''}")
            others = lines + marks["outlines"]
            hidden = sum(
                x0 < right and x1 > left and y0 < bottom and y1 > top
                for left, top, right, bottom in marks["labels"]
                for x0, y0, x1, y1 in others
            )
            self.check("Labels hide no text and no other mark", hidden == 0)
            self.next_answer()
        finally:
            self.desktop.evaluate("test.extension()._marks.clear(); 1")
            self.desktop.evaluate(f"test.showPicture({json.dumps(str(self.page))}); 1")

    def show_board_again(self, drawn):
        self.desktop.evaluate("test.extension()._closeBoard(); 1")
        self.open_menu()
        self.desktop.evaluate("test.openRecent(); 1")
        time.sleep(1)
        self.desktop.evaluate("test.chooseInMenu('Show the picture again'); 1")
        time.sleep(2)
        state = self.desktop.state()
        self.check(
            "The menu shows the picture again",
            state["hasBoard"] and state["drawings"] == drawn,
        )

    def check_sync(self, answer, recording, began):
        """Compares when words were really heard with when their drawings really
        appeared."""
        result = self.desktop.run(
            [self.listen, str(self.desktop.data), str(recording), "16000"], seconds=120
        )
        heard = [
            (began + float(seconds), "".join(words(word)))
            for seconds, word in (
                line.split(" ", 1) for line in result.stdout.splitlines()
            )
        ]
        if not heard:
            raise Problem(f"Nothing was heard. {result.stderr[-200:]}")
        drawn = self.desktop.evaluate("test.drawn")
        first = min(drawing["time"] for drawing in drawn) - heard[0][0]
        self.check(
            "Drawings wait for the voice",
            first > -0.3,
            f"the first one after {first:.1f} s",
        )
        distances, missing = [], []
        for label, word in words_of_drawings(answer):
            times = [time for time, other in heard if word and other.startswith(word)]
            if not times:
                missing.append(label)
            for drawing in drawn:
                if drawing["label"] == label and times:
                    distances.append(
                        (
                            min((drawing["time"] - time for time in times), key=abs),
                            label,
                        )
                    )
        if missing:
            self.say(
                "     not compared, because the voice doesn't say it nearby: "
                f"{', '.join(missing)}"
            )
        if not distances:
            self.check(
                "Drawings appear with their words",
                False,
                "there was nothing to compare",
            )
            return
        self.say(
            "     "
            + ", ".join(f"{label} {distance:+.1f} s" for distance, label in distances)
        )
        worst, label = max(distances, key=lambda pair: abs(pair[0]))
        self.check(
            "Drawings appear with their words",
            abs(worst) <= MAX_DISTANCE,
            f"{len(distances)} compared, “{label}” is the furthest with {worst:+.1f} s",
        )

    def test_flow(self):
        """Looks back at all answers."""
        pauses = re.findall(r"the voice paused for ([\d.]+) s (.*)", self.app_log())
        inside = [
            float(seconds) for seconds, place in pauses if place == "within a sentence"
        ]
        between = [
            float(seconds) for seconds, place in pauses if place == "between sentences"
        ]
        self.check(
            "No pause at a comma",
            max(inside, default=0) <= MAX_PAUSE,
            f"{len(inside)} sentences were split, longest pause "
            f"{max(inside, default=0):.2f} s",
        )
        self.say(
            f"     longest pause between sentences {max(between, default=0):.2f} s"
        )
        # Whoever asks for another style may well hear “Sure”.
        empty = [
            text
            for entry in self.history()
            if "[STYLE:" not in entry["answer"]
            if FILLER.match(text := spoken(entry["answer"]))
        ]
        self.check(
            "Answers begin with something useful",
            not empty,
            "; ".join(text[:40] for text in empty),
        )

    def test_typed(self):
        self.command("ask", "What is the battery level?")
        self.check("Typed question", "84" in self.next_answer()["answer"])

    def press(self, *keys):
        self.desktop.evaluate(
            f"test.keys({list(keys)}, true); test.keys({list(keys)[::-1]}, false); 1"
        )

    def open_line(self, action):
        action()
        wait_until(
            lambda: self.front_window() == "Ask Cresco", 5, "Opening the line to type"
        )
        # Until it has faded in.
        time.sleep(0.5)

    def ask_in_line(self, question):
        for letter in question.encode():
            self.press(letter)
            time.sleep(0.02)

    def test_line(self):
        """The line to type a question, which answers as text or aloud."""
        window = self.desktop.start(
            "notes",
            [
                *("zenity", "--text-info", "--title=Notes"),
                *("--width=1700", "--height=1000"),
            ],
        )
        self.desktop.evaluate("test.hidePicture(); 1")
        time.sleep(2)
        recorder, recording = self.start_recording()
        try:
            self.open_line(lambda: self.press(*TYPE))
            self.ask_in_line("battery level?")
            self.desktop.picture("line")
            place = self.desktop.evaluate(
                "const r = global.display.focus_window.get_frame_rect(); "
                "[r.x + r.width / 2, r.y + r.height / 2]"
            )
            self.check(
                "The line is in the middle",
                abs(place[0] - 960) < 20 and abs(place[1] - 600) < 40,
                f"{place[0]:.0f},{place[1]:.0f}",
            )
            self.press(ENTER)
            wait_until(lambda: self.phase() == "thinking", 5, "Thinking")
            self.check(
                "The line is gone, and the window before is in front again",
                self.desktop.evaluate("global.display.focus_window?.title") == "Notes",
            )
            wait_until(lambda: self.phase() == "answering", 40, "The answer")
            time.sleep(0.5)
            self.desktop.picture("line-answer")
            state = self.desktop.state()
            self.check(
                "The answer appears as text", bool(state["caption"]), state["caption"]
            )
            entry = self.next_answer()
            self.check("Asks what was typed", entry["question"] == "battery level?")
            wait_until(lambda: self.phase() == "idle", 30, "The end")
            sound = array.array(
                "h", recording.read_bytes()[: recording.stat().st_size // 2 * 2]
            )
            self.check("The answer is silent", max(map(abs, sound), default=0) < 200)

            self.open_menu()
            self.open_line(
                lambda: self.desktop.evaluate(
                    "test.chooseInMenu('Type a question…'); 1"
                )
            )
            self.press(TAB)
            self.press(SPACE)
            self.ask_in_line("battery level?")
            self.desktop.picture("line-aloud")
            self.press(ENTER)
            wait_until(lambda: self.phase() == "speaking", 40, "The voice")
            self.check("The button switches the voice on", True)
            self.check("And it stays on", self.settings().get("typed_aloud") is True)
            self.next_answer()
            self.calm_down()

            self.open_line(lambda: self.command("type"))
            self.press(ESCAPE)
            time.sleep(0.5)
            self.check("Esc closes the line", self.front_window() is None)
        finally:
            recorder.terminate()
            recorder.wait(timeout=5)
            window.terminate()
            self.desktop.evaluate(f"test.showPicture({json.dumps(str(self.page))}); 1")

    def test_page(self):
        """The answer is far below what the window shows."""
        page = self.desktop.folder / "rules.txt"
        rules = "".join(
            f"Rule {number}: Goods come back within a month.\n"
            for number in range(1, 301)
        )
        page.write_text(f"{rules}The refund code is MARMALADE 42.\n")
        window = self.desktop.start(
            "page",
            ["zenity", "--text-info", "--title=Shop rules", f"--filename={page}"],
        )
        self.desktop.evaluate("test.hidePicture(); 1")
        time.sleep(2.5)
        self.command("ask", "What is the refund code on this page?")
        entry = self.next_answer()
        self.desktop.picture("whole-page")
        window.terminate()
        self.desktop.evaluate(f"test.showPicture({json.dumps(str(self.page))}); 1")
        self.check(
            "Reads what is below the visible part",
            "marmalade" in entry["answer"].lower(),
        )
        reads = re.findall(r"read \d+ elements of the page in [\d.]+ s", self.app_log())
        self.say(f"     {reads[-1] if reads else 'nothing was read'}")

    def test_scroll(self):
        """Cresco asks to scroll, and goes on by itself once that has happened."""
        page = self.desktop.folder / "prices.txt"
        # Lines of different lengths, as in a real text.
        page.write_text(
            "".join(
                f"{number} " + "goods " * (number * 7 % 13) + "\n"
                for number in range(1, 301)
            )
        )
        window = self.desktop.start(
            "prices",
            [
                "zenity",
                "--text-info",
                "--title=Prices",
                "--width=1200",
                "--height=900",
                f"--filename={page}",
            ],
        )
        self.desktop.evaluate("test.hidePicture(); test.move(960, 600); 1")
        time.sleep(2.5)
        self.command("ask", "Show me the prices on this page.")
        try:
            wait_until(
                lambda: self.phase() == "waitingForScroll", 40, "Asking to scroll"
            )
            self.next_answer(5)
            self.desktop.picture("asks-to-scroll")
            self.desktop.evaluate("test.move(900, 500); 1")
            time.sleep(3)
            self.check(
                "Moving the mouse is not scrolling",
                self.phase() == "waitingForScroll",
                self.phase(),
            )
            self.desktop.evaluate("test.scroll(960, 600, 6); 1")
            start = time.monotonic()
            wait_until(lambda: self.phase() == "thinking", 10, "Noticing the scrolling")
            self.check(
                "Notices the scrolling", True, f"after {time.monotonic() - start:.1f} s"
            )
            self.arrow_at(ROWS["guide"])
            self.desktop.picture("scrolled")
            self.next_answer()
            self.check(
                "Goes on after the scrolling",
                self.history()[-1]["question"] == "After scrolling",
            )
        finally:
            window.terminate()
            self.desktop.evaluate(f"test.showPicture({json.dumps(str(self.page))}); 1")

    def test_follow(self):
        """A mark stays on its target while the user scrolls, and goes away with the
        window."""
        page = self.desktop.folder / "list.txt"
        page.write_text(
            "".join(
                f"{number} " + "goods " * (number * 7 % 13) + "\n"
                for number in range(1, 301)
            )
        )
        window = self.desktop.start(
            "list",
            [
                "zenity",
                "--text-info",
                "--title=List",
                "--width=1200",
                "--height=900",
                f"--filename={page}",
            ],
        )
        self.desktop.evaluate("test.hidePicture(); test.move(1400, 600); 1")
        time.sleep(2.5)
        left, top, right, bottom = 380, 600, 700, 660
        moved = "test.movedMarks()"

        def inside(name, down=0):
            """What the box surrounds, without its line and the arrow that has drawn
            it."""
            with Image.open(self.desktop.picture(name)) as picture:
                return (
                    picture.convert("RGB")
                    .crop((left + 10, top + down + 10, right - 40, bottom + down - 10))
                    .tobytes()
                )

        try:
            self.desktop.evaluate(f"test.drawBox({left}, {top}, {right}, {bottom}); 1")
            wait_until(
                lambda: not self.desktop.state()["isDrawing"],
                5,
                "The end of the drawing",
            )
            target = inside("mark")
            self.desktop.evaluate("test.scroll(1400, 600, 3); 1")
            time.sleep(1.5)
            places = self.desktop.evaluate(moved)
            is_right = (
                len(places) == 1
                and places[0] < 0
                and inside("mark-scrolled", round(places[0])) == target
            )
            self.check("A mark stays on its target", is_right, f"moved by {places}")
            self.desktop.evaluate("test.scroll(1400, 600, 30); 1")
            time.sleep(2)
            self.desktop.evaluate("test.scroll(1400, 600, -40); 1")
            time.sleep(2)
            places = self.desktop.evaluate(moved)
            self.check(
                "It is back after scrolling there and back",
                places == [0],
                f"moved by {places}",
            )
            window.terminate()
            window.wait(timeout=5)
            wait_until(
                lambda: not self.desktop.evaluate(moved), 3, "The end of the mark"
            )
            self.check("It goes away with the window", True)
        finally:
            window.terminate()
            self.desktop.evaluate(f"test.showPicture({json.dumps(str(self.page))}); 1")

    def test_typing(self):
        """A guide goes on by itself after typing and after a key, but not after a
        click."""
        log = "name"
        window = self.desktop.start(
            log, ["zenity", "--entry", "--title=Name", "--text=Your name"]
        )
        self.desktop.evaluate("test.hidePicture(); 1")
        time.sleep(2.5)

        def press(*keys):
            self.desktop.evaluate(
                f"test.keys({list(keys)}, true); test.keys({list(keys)[::-1]}, false); "
                "1"
            )

        try:
            self.command("ask", "Guide me through it. How do I enter my name?")
            wait_until(
                lambda: self.phase() == "waitingForKeys", 40, "Waiting for the typing"
            )
            self.next_answer(5)
            self.check(
                "The plan stays silent",
                "PLAN" not in (self.desktop.state()["caption"] or ""),
            )
            # A click outside of the field, whose movement and buttons are no keys.
            self.desktop.evaluate("test.click(960, 900); 1")
            time.sleep(3.5)
            self.check(
                "The mouse is not typing",
                self.phase() == "waitingForKeys",
                self.phase(),
            )
            for letter in b"Ada":
                press(letter)
                time.sleep(1.5)
                if self.phase() != "waitingForKeys":
                    raise Problem("It did not wait for the end of the typing")
            start = time.monotonic()
            wait_until(lambda: self.phase() == "thinking", 5, "Noticing the typing")
            self.check(
                "Notices the end of the typing",
                True,
                f"{1.5 + time.monotonic() - start:.1f} s after the last key",
            )
            wait_until(
                lambda: self.phase() == "waitingForKeys", 40, "Waiting for the key"
            )
            self.next_answer(5)
            self.desktop.picture("waits-for-a-key")
            press(0xFF0D)
            wait_until(lambda: self.phase() == "thinking", 5, "Noticing the key")
            self.next_answer()
            self.check(
                "Goes on after a key",
                self.history()[-1]["question"] == "After pressing a key",
            )
            window.wait(timeout=5)
            text = (self.desktop.folder / f"{log}.log").read_text().strip().splitlines()
            self.check(
                "The app gets the keys as well", text[-1:] == ["Ada"], str(text[-1:])
            )
        finally:
            window.terminate()
            self.desktop.evaluate(f"test.showPicture({json.dumps(str(self.page))}); 1")

    def test_loading(self):
        """A page that loads slowly after a click. The user has nothing to do until
        it is there."""
        window = subprocess.Popen(
            ["zenity", "--text-info", "--title=Slow", "--width=1200", "--height=900"],
            stdin=subprocess.PIPE,
            text=True,
            env=self.desktop.environment,
        )

        def show(text):
            window.stdin.write(text)
            window.stdin.flush()

        show("Link to the slow page\n")
        self.desktop.evaluate("test.hidePicture(); 1")
        time.sleep(2.5)
        try:
            self.command("ask", "Guide me through it. How do I open the slow page?")
            wait_until(lambda: self.phase() == "waiting", 40, "Waiting for the click")
            self.next_answer(5)
            self.desktop.evaluate("test.click(960, 600); 1")
            self.next_answer()
            time.sleep(2)
            self.check(
                "Waits while nothing has changed",
                self.phase() == "thinking",
                self.phase(),
            )
            show(
                "".join(
                    f"{number} " + "goods " * (number * 7 % 23) + "\n"
                    for number in range(1, 80)
                )
            )
            start = time.monotonic()
            wait_until(lambda: self.phase() == "speaking", 9, "Noticing the page")
            self.check(
                "Goes on once the page is there",
                True,
                f"speaks after {time.monotonic() - start:.1f} s",
            )
            self.next_answer()
            self.check(
                "Looks again by itself",
                self.history()[-1]["question"] == "After waiting",
            )
        finally:
            window.terminate()
            self.desktop.evaluate(f"test.showPicture({json.dumps(str(self.page))}); 1")

    def test_command(self):
        """A long command that stays visible until it is typed, and then runs for a
        while, as in a terminal."""
        window = subprocess.Popen(
            [
                "zenity",
                "--text-info",
                "--title=Terminal",
                "--width=1200",
                "--height=900",
            ],
            stdin=subprocess.PIPE,
            text=True,
            env=self.desktop.environment,
        )

        def show(text):
            window.stdin.write(text)
            window.stdin.flush()

        def press_a_key():
            # Enter would close this window.
            self.desktop.evaluate(
                "test.keys([0x61], true); test.keys([0x61], false); 1"
            )

        show("[ada@computer:~]$ update\n")
        self.desktop.evaluate("test.hidePicture(); 1")
        time.sleep(2.5)
        try:
            self.command("ask", "Guide me through it. How do I run the update?")
            wait_until(
                lambda: self.phase() == "waitingForKeys", 40, "Waiting for the command"
            )
            answer = self.next_answer(5)["answer"]
            written = re.search(r"\[COMMAND\](.*)\[/COMMAND\]", answer)
            card = self.desktop.state()["command"]
            self.check(
                "Shows the whole command",
                bool(written and card)
                and card["text"] == written[1].strip()
                and not card["isCut"],
                card["text"] if card else "no card",
            )
            self.desktop.picture("command")
            self.desktop.evaluate(
                f"test.click({card['copy']['x']}, {card['copy']['y']}); 1"
            )
            time.sleep(0.5)
            self.check("Copies the command", self.copied() == card["text"])
            time.sleep(3)
            self.check(
                "Copying is not typing", self.phase() == "waitingForKeys", self.phase()
            )
            press_a_key()
            wait_until(lambda: self.phase() == "thinking", 10, "Noticing the typing")
            self.check(
                "The command stays while Claude looks",
                self.desktop.state()["command"] is not None,
            )
            wait_until(
                lambda: self.phase() == "waitingForEnd", 40, "Waiting for the end"
            )
            self.next_answer(5)
            self.check(
                "The command goes away once it runs",
                self.desktop.state()["command"] is None,
            )
            time.sleep(4)
            self.check(
                "Waits while the command is running",
                self.phase() == "waitingForEnd",
                self.phase(),
            )
            show("[ada@computer:~]$\n")
            start = time.monotonic()
            wait_until(lambda: self.phase() == "thinking", 10, "Noticing the end")
            self.check(
                "Notices that the command has finished",
                True,
                f"after {time.monotonic() - start:.1f} s",
            )
            self.next_answer()
            self.show_command_again(card["text"])
        finally:
            window.terminate()
            self.desktop.evaluate(f"test.showPicture({json.dumps(str(self.page))}); 1")

    def copied(self):
        self.desktop.evaluate("test.readClipboard(); 1")
        time.sleep(0.5)
        return self.desktop.evaluate("test.copied")

    def show_command_again(self, command):
        self.calm_down()
        self.open_menu()
        # The newest answer has no command, so the one with the command is further down.
        self.desktop.evaluate(
            "test.openRecent(item => item.menu._getMenuItems().length > 1); 1"
        )
        time.sleep(1)
        self.desktop.picture("menu-command")
        self.desktop.evaluate("test.chooseInMenu('Show the command again'); 1")
        time.sleep(1)
        card = self.desktop.state()["command"]
        self.check("The menu shows the command again", card and card["text"] == command)
        self.desktop.evaluate(
            f"test.click({card['close']['x']}, {card['close']['y']}); 1"
        )
        time.sleep(0.5)
        self.check("The card can be closed", self.desktop.state()["command"] is None)
        self.desktop.evaluate("test.extension()._command.show('cd /tmp\\nls', null); 1")
        card = self.desktop.state()["command"]
        self.check(
            "Several lines can't be copied, because pasting could run them",
            card["text"] == "cd /tmp\nls" and card["copy"] is None,
        )
        self.desktop.evaluate("test.extension()._command.hide(); 1")

    def test_stop(self):
        self.command("ask", "Tell me in detail what every setting on this page does.")
        wait_until(lambda: self.phase() == "speaking", 40, "The voice")
        self.check(
            "The icon shows bars while Cresco speaks",
            self.desktop.state()["hasBars"],
        )
        time.sleep(1)
        start = time.monotonic()
        self.desktop.evaluate(
            f"test.keys({list(TALK)}, true); test.later(60, () => "
            f"test.keys({list(reversed(TALK))}, false)); 1"
        )
        wait_until(lambda: self.phase() == "idle", 5, "Stopping with a tap")
        self.check(
            "A tap on the key stops the answer",
            True,
            f"after {time.monotonic() - start:.1f} s",
        )

    def test_release(self):
        """People let go of the keys in any order. GNOME reports it only if the last
        key comes up first."""
        for name, keys, phase in (
            ("ask", TALK, "listening"),
            ("dictate", DICTATE, "dictating"),
        ):
            missed, wrong_icon = [], []
            for order in itertools.permutations(keys):
                self.desktop.evaluate(f"test.keys({list(keys)}, true); 1")
                wait_until(lambda goal=phase: self.phase() == goal, 5, "Listening")
                time.sleep(0.6)
                was_orange = self.desktop.state()["isIconOrange"]
                self.desktop.evaluate(f"test.release({list(order)}, 70); 1")
                try:
                    wait_until(lambda goal=phase: self.phase() != goal, 1.5, "Stopping")
                except Problem:
                    missed.append(" ".join(KEY_NAMES[key] for key in order))
                if not was_orange or self.desktop.state()["isIconOrange"]:
                    wrong_icon.append(" ".join(KEY_NAMES[key] for key in order))
                # The other keys come up a little later.
                time.sleep(0.3)
                self.calm_down()
            self.check(
                f"Stops when you let go of the keys to {name}",
                not missed,
                f"but not in the order {', '.join(missed)}"
                if missed
                else "in every order",
            )
            self.check(
                "The icon is orange only while the microphone is on",
                not wrong_icon,
                f"but not in the order {', '.join(wrong_icon)}" if wrong_icon else "",
            )

    def test_silence(self):
        """A lost release must not record for minutes, but whoever holds the keys may
        think in peace."""
        self.desktop.evaluate(f"test.keys({list(DICTATE)}, true); 1")
        time.sleep(1)
        self.desktop.picture("dictating")
        time.sleep(12)
        self.check(
            "Keeps listening while you hold the keys", self.phase() == "dictating"
        )
        self.desktop.evaluate(f"test.release({list(DICTATE)}, 70); 1")
        self.calm_down()
        self.command("dictate", "toggle")
        wait_until(lambda: self.phase() == "dictating", 5, "Listening")
        start = time.monotonic()
        wait_until(lambda: self.phase() != "dictating", 15, "Stopping after a silence")
        self.check(
            "Stops after a long silence",
            True,
            f"after {time.monotonic() - start:.0f} s",
        )

    def test_dictation(self):
        self.dictate("Dictation into another app")

    def test_menu(self):
        """The keys of apps normally do nothing while a menu of the desktop is open."""

        def open_calendar():
            self.desktop.evaluate("test.click(960, 14); 1")
            wait_until(self.has_calendar, 5, "Opening the calendar")

        def look():
            wait_until(lambda: self.phase() == "dictating", 5, "Listening")
            self.check("The calendar stays open while you speak", self.has_calendar())
            self.desktop.picture("dictating-with-calendar")

        self.dictate("Dictation while the calendar is open", open_calendar, look)

    def has_calendar(self):
        return self.desktop.evaluate("Main.panel.statusArea.dateMenu.menu.isOpen")

    def dictate(self, name, prepare=None, during=None):
        log = f"dictation-{len(self.lines)}"
        window = self.desktop.start(
            log, ["zenity", "--entry", "--title=Dictation", "--text=Text"]
        )
        time.sleep(2.5)
        self.desktop.evaluate("test.hidePicture(); 1")
        if prepare:
            prepare()
            time.sleep(1)
        self.hold(DICTATE, "dictation", during)
        wait_until(lambda: self.phase() == "idle", 20, "The dictation")
        time.sleep(1)
        self.desktop.picture(log)
        self.desktop.evaluate(
            "test.keys([0xff0d], true); test.keys([0xff0d], false); 1"
        )
        window.wait(timeout=5)
        text = (self.desktop.folder / f"{log}.log").read_text().strip().splitlines()
        share = likeness(SPEECH["dictation"][1], text[-1] if text else "")
        self.check(name, share >= 80, f"{share}% of the words")

    def test_style(self):
        self.hold(TALK, "style")
        self.next_answer()
        style = wait_until(
            lambda: self.settings().get("answer_style"), 5, "Remembering the wish"
        )
        self.check("Remembers how you like the answers", True, f"“{style}”")

    def settings(self):
        return tomllib.loads(self.desktop.config.read_text())

    def test_hiding(self):
        self.calm_down()
        time.sleep(20)
        state = self.desktop.state()
        self.check("Arrow hides when nobody uses it", not state["isVisible"])
        self.check(
            "Captions and suggestions go away",
            state["caption"] is None and not state["suggestions"],
        )
        self.desktop.picture("nothing-left")

    def test_window(self):
        self.open_menu()
        self.desktop.picture("menu")
        recent = self.desktop.evaluate("test.recent()")
        self.check(
            "Last questions in the menu",
            [entry["question"] for entry in recent]
            == [entry["question"] for entry in self.history()[:-4:-1]],
            f"{len(recent)} questions",
        )
        self.desktop.evaluate("test.openRecent(); 1")
        time.sleep(1)
        self.desktop.picture("menu-answer")
        for entry in ("Usage", "Settings", "About Cresco"):
            self.open_menu()
            self.desktop.evaluate(f"test.chooseInMenu({json.dumps(entry)}); 1")
            time.sleep(2)
            self.desktop.picture(f"window-{entry.split()[0].lower()}")
            title = self.front_window()
            # GNOME translates the title of the about dialog.
            is_about = title not in (None, "Cresco Settings")
            self.check(
                f"{entry} in the menu",
                title and is_about == entry.startswith("About"),
                title or "no window",
            )
            self.close_windows()
        self.check(
            "History", len(self.history()) >= 8, f"{len(self.history())} answers"
        )

    def test_deleting(self):
        self.command("settings")
        time.sleep(2)
        for keys in (
            [0xFFE9, 0x64],
            [0xFF0D],
        ):  # Alt and D, then Enter for the question whether it is meant
            self.desktop.evaluate(
                f"test.keys({keys}, true); test.keys({keys[::-1]}, false); 1"
            )
            time.sleep(1)
            self.desktop.picture(f"deleting-{len(keys)}")
        self.check(
            "Delete All",
            not self.history() and not self.desktop.evaluate("test.recent()"),
        )
        self.close_windows()

    def test_quit(self):
        self.command("quit")
        wait_until(lambda: self.desktop.state()["caption"] == "Vale", 5, "The goodbye")
        time.sleep(0.3)
        self.desktop.picture("goodbye")
        wait_until(lambda: not self.desktop.state()["hasIcon"], 5, "The end of Cresco")
        self.check("Says goodbye, then quits", self.desktop.state()["caption"] is None)

    def open_menu(self):
        self.desktop.evaluate("test.extension()._indicator.menu.open(); 1")
        time.sleep(1)

    def front_window(self):
        """The title of the window in front, if it belongs to Cresco."""
        return self.desktop.evaluate(
            "const w = global.display.focus_window; "
            "w?.get_wm_class()?.includes('Cresco') ? w.title : null"
        )

    def close_windows(self):
        self.desktop.evaluate(
            "global.get_window_actors().forEach(a => "
            "a.meta_window.delete(global.get_current_time())); 1"
        )
        time.sleep(1)

    def cost(self):
        answers = {"input": 0, "stored": 0, "recalled": 0, "output": 0, "answers": 0}
        try:
            log = tomllib.loads((self.desktop.data / "usage.toml").read_text())
        except OSError:
            return
        for models in log.values():
            for tally in models.values():
                for name in answers:
                    answers[name] += tally.get(name, 0)
        dollars = (
            answers["input"] * 2
            + answers["stored"] * 2.5
            + answers["recalled"] * 0.1
            + answers["output"] * 10
        ) / 1e6
        self.say(
            f"\nCost of these answers: ${dollars:.3f} for {answers['answers']}, "
            f"{answers}"
        )

    def run_all(self):
        self.step("Start", self.test_start)
        self.desktop.evaluate(f"test.showPicture({json.dumps(str(self.page))}); 1")
        self.step("Question by voice", self.test_question)
        if not self.history():
            self.say("     Without an answer from Claude, the rest makes no sense.")
            return
        self.step("Step by step", self.test_guide)
        self.step("German", self.test_german)
        self.step("Circling", self.test_circle)
        self.step("Picture board", self.test_board)
        self.step("Labels beside boxes", self.test_marks)
        self.step("Typed question", self.test_typed)
        self.step("Line to type", self.test_line)
        self.step("Whole page", self.test_page)
        self.step("Scrolling", self.test_scroll)
        self.step("Marks on a page", self.test_follow)
        self.step("Typing", self.test_typing)
        self.step("Loading", self.test_loading)
        self.step("Command", self.test_command)
        self.step("Stopping", self.test_stop)
        self.step("Letting go", self.test_release)
        self.step("Silence", self.test_silence)
        self.step("Dictation", self.test_dictation)
        self.step("Open menu", self.test_menu)
        self.step("Answer style", self.test_style)
        self.step("Voice", self.test_flow)
        self.step("Hiding", self.test_hiding)
        self.step("Window", self.test_window)
        self.step("Deleting", self.test_deleting)
        self.step("Quitting", self.test_quit, is_last=True)
        self.cost()


def record_speech(desktop, speak, models):
    folder = desktop.folder / "speech"
    folder.mkdir()
    text = "".join(
        f"{name}|{language}|{line}\n" for name, (language, line) in SPEECH.items()
    )
    subprocess.run(
        [speak, str(models), str(folder)],
        input=text,
        text=True,
        check=True,
        env=desktop.environment,
        stderr=subprocess.DEVNULL,
        timeout=120,
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, default=Path("cresco-test"))
    parser.add_argument(
        "--data",
        type=Path,
        default=stored(
            Path(os.environ.get("XDG_DATA_HOME") or Path.home() / ".local/share")
        ),
        help="folder with the speech models, which is only read",
    )
    parser.add_argument(
        "--pretend", metavar="URL", help="stand-in for Claude, for development builds"
    )
    parser.add_argument(
        "--without-comparison", action="store_true", help="leave out the other models"
    )
    options = parser.parse_args()
    tools = {
        name: os.environ[f"CRESCO_TEST_{name.upper()}"]
        for name in (
            "app",
            "examples",
            "data_dirs",
            "portals",
            "portal",
            "portal_gnome",
            "bus_config",
        )
    }
    models = options.data / "models"
    if not models.is_dir():
        sys.exit(f"The speech models are missing in {models}.")
    keyring = os.environ.get(
        "DBUS_SESSION_BUS_ADDRESS", f"unix:path=/run/user/{os.getuid()}/bus"
    )
    output = options.output.resolve()

    with Desktop(tools, output) as desktop:
        (desktop.data / "models").symlink_to(models.resolve())
        desktop.config.write_text(f"monthly_limit = {LIMIT}\n")
        record_speech(desktop, f"{tools['examples']}/speak", desktop.data)
        test = Test(desktop, tools["app"], options.pretend)
        test.keyring_bus = keyring
        test.listen = f"{tools['examples']}/listen"
        desktop.start("app", [tools["app"], "--background"], test.app_environment())
        test.page = shutil.copy(
            HERE / "../../data/test-screen.png", desktop.folder / "screen.png"
        )
        test.next_page = shutil.copy(
            HERE / "next-screen.png", desktop.folder / "next-screen.png"
        )
        test.run_all()
        if not options.without_comparison and test.history():
            test.say("\nOther models and smaller pictures")
            result = desktop.run(
                [f"{tools['examples']}/compare"], test.app_environment(), 900
            )
            test.say(
                result.stdout
                if result.returncode == 0
                else f"FAIL {result.stderr[-500:]}"
            )
    test.say(
        f"\n{test.failures} checks failed" if test.failures else "\nEverything works"
    )
    (output / "report.txt").write_text("\n".join(test.lines) + "\n")
    print(f"The report and the pictures are in {output}")
    sys.exit(bool(test.failures))


if __name__ == "__main__":
    main()
