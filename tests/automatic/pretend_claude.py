"""A stand-in for Claude, to try the automatic test without spending anything.

Only development builds of Linux Buddy accept it: `run.py --pretend
http://127.0.0.1:8765`.
"""

import http.server
import json
import re
import sys
import time

# As long as a real one, and with brackets, which also mark the tags.
COMMAND = (
    "nix flake update nixpkgs --flake ~/nixos && [[ -f ~/nixos/flake.lock ]] && "
    "sudo nixos-rebuild switch --flake ~/nixos#$(hostname) 2>&1 | "
    "grep -v '^warning: [Gg]it tree' | tee ~/update.log"
)
ANSWERS = [
    (
        "run the update",
        (
            f"[LANG:en][COMMAND]{COMMAND}[/COMMAND]"
            "Type the command that you see on the card, and press Enter. "
            "It brings your system up to date. [TYPE]"
        ),
    ),
    ("time has passed", "[LANG:en]The page is there now."),
    (
        "open the slow page",
        (
            "[LANG:en][POINT:960,600:Link:screen1]"
            "Click on the link in the middle of the page. [NEXT]"
        ),
    ),
    (
        "clicked",
        (
            "[LANG:en][POINT:830,462:Headphones:screen1]"
            "Well done. Now click on Headphones."
        ),
    ),
    ("typed", "[LANG:en]That looks right. Now press Enter. [PRESS]"),
    ("pressed a key", "[LANG:en]That is it, your name is saved."),
    (
        "enter my name",
        (
            "[LANG:en]Type your name into the field in the middle of the screen. [TYPE]"
            "[PLAN:1 type the name into the field. 2 press Enter.]"
        ),
    ),
    ("scrolled", "[LANG:en][POINT:960,600:Prices:screen1]Here are the prices."),
    (
        "prices",
        (
            "[LANG:en]The prices are further down. "
            "Please scroll down until you see them. [SCROLL]"
        ),
    ),
    (
        "volume",
        (
            "[LANG:en][POINT:530,461:Sound:screen1]"
            "Click on Sound in the list on the left. There you can change the volume. "
            "[SUGGEST:How do I mute it?]"
        ),
    ),
    (
        "two paragraphs",
        (
            "[LANG:en]"
            # Too low for its four lines, as in an answer of the real Claude.
            "[DRAW:box|656,396,628,83|orange|cause|screen1]"
            "The first paragraph is about the cause. "
            "[DRAW:box|656,500,628,91|blue|question|screen1]"
            "The second one is a question to you."
        ),
    ),
    ("mute", "[LANG:en]Click on the small loudspeaker next to the volume."),
    (
        "headphones",
        (
            "[LANG:en][POINT:530,337:Bluetooth:screen1][NEXT]"
            "Click on Bluetooth in the list on the left. "
            "I will wait until you have done that, "
            "and then we go on with the next step."
        ),
    ),
    (
        "drucker",
        (
            "[LANG:de][POINT:530,647:Printers:screen1]"
            "Klick links auf Printers. Dort kannst du ihn einrichten."
        ),
    ),
    (
        "und bluetooth",
        (
            "[LANG:de][POINT:530,337:Bluetooth:screen1]"
            "Das findest du links direkt darunter."
        ),
    ),
    ("for?", "[LANG:en]This sets when the computer goes to sleep by itself."),
    (
        "heat pump",
        (
            "[LANG:en][BOARD:Heat pump]"
            "[DRAW:box|60,100,240,180|blue fill|Outside|board]"
            # Its label would cover the one of the box, as in an answer of the real
            # Claude.
            "[DRAW:arrow|20,190,120,250|blue|Air|board]"
            "[DRAW:circle|500,190,110,90|purple fill|Pump|board]"
            "The cold air outside still has some heat, "
            "and a fan moves that air to the pump. "
            "Then it presses the heat through a pipe, "
            "which goes all the way into the house. "
            # Too late, as the real Claude sometimes does it.
            "[DRAW:flow|300,190,390,190|orange||board]"
            "[DRAW:arrow|610,190,700,190|red|Pipe|board]"
            "[DRAW:box|700,100,240,180|red fill|House|board]"
        ),
    ),
    ("battery", "[LANG:en]The battery level is 84 percent."),
    (
        "in detail",
        "[LANG:en]" + "This setting changes how the computer uses its battery. " * 8,
    ),
    ("short", "[LANG:en]Sure, I will. [STYLE:Short answers.]"),
]


class Claude(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        body = json.dumps(
            {
                "id": "claude-sonnet-5-6",
                "type": "model",
                "display_name": "Pretend",
                "created_at": "2026-01-01T00:00:00Z",
            }
        ).encode()
        self.send_response(200)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        request = json.loads(self.rfile.read(int(self.headers["content-length"])))
        content = request["messages"][-1]["content"]
        texts = [part["text"] for part in content if part["type"] == "text"]
        question = texts[-1].lower() if texts else ""
        answer = next(
            (answer for key, answer in ANSWERS if key in question),
            "[LANG:en]I do not know.",
        )
        wants_page = "refund code" in question and "tools" in request
        if results := [
            json.dumps(part["content"])
            for part in content
            if part["type"] == "tool_result"
        ]:
            code = re.search(r"refund code is ([A-Z]+ \d+)", results[0])
            answer = (
                f"[LANG:en]The refund code is {code[1]}."
                if code
                else "[LANG:en]I cannot read that page."
            )
        if "clicked" in question and "slow page" in json.dumps(
            request["messages"][-3:-1]
        ):
            answer = "[LANG:en]The page is still loading. [WAIT]"
        if "update" in json.dumps(request["messages"][-3:-1]) and "typed" in question:
            answer = (
                "[LANG:en]The update is running. I wait until it has finished. "
                "[RUNNING]"
            )
        if "for?" in question and not any("circled" in text for text in texts):
            answer = "[LANG:en]Nothing was circled."
        area = re.search(
            r"circled the area from \d+,(\d+) to \d+,(\d+)", " ".join(texts)
        )
        # One line of the made-up window is 64 high, with 16 to the next.
        if area and int(area[2]) - int(area[1]) > 130:
            answer = (
                "[LANG:en]These are Dim screen, Automatic suspend and "
                "Show battery percentage."
            )
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.end_headers()
        usage = {
            "input_tokens": 3000,
            "output_tokens": 1,
            "cache_read_input_tokens": 1900,
            "cache_creation_input_tokens": 0,
        }
        self.send(
            {
                "type": "message_start",
                "message": {
                    "id": "m",
                    "type": "message",
                    "role": "assistant",
                    "model": request["model"],
                    "content": [],
                    "stop_reason": None,
                    "stop_sequence": None,
                    "usage": usage,
                },
            }
        )
        if wants_page:
            self.send(
                {
                    "type": "content_block_start",
                    "index": 0,
                    "content_block": {
                        "type": "tool_use",
                        "id": "call",
                        "name": "read_page",
                        "input": {},
                    },
                }
            )
            self.finish_message("tool_use")
            return
        self.send(
            {
                "type": "content_block_start",
                "index": 0,
                "content_block": {"type": "text", "text": ""},
            }
        )
        time.sleep(0.8)
        for start in range(0, len(answer), 12):
            self.send(
                {
                    "type": "content_block_delta",
                    "index": 0,
                    "delta": {"type": "text_delta", "text": answer[start : start + 12]},
                }
            )
            time.sleep(0.03)
        self.finish_message("end_turn")

    def finish_message(self, reason):
        self.send({"type": "content_block_stop", "index": 0})
        self.send(
            {
                "type": "message_delta",
                "delta": {"stop_reason": reason, "stop_sequence": None},
                "usage": {"output_tokens": 90},
            }
        )
        self.send({"type": "message_stop"})

    def send(self, event):
        self.wfile.write(
            f"event: {event['type']}\ndata: {json.dumps(event)}\n\n".encode()
        )
        self.wfile.flush()


if __name__ == "__main__":
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 8765
    http.server.ThreadingHTTPServer(("127.0.0.1", port), Claude).serve_forever()
