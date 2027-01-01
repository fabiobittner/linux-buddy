// The tryout page: the arrow as the extension draws and moves it, with
// controls.
import { BESIDE, Chase, SPRING } from "../extension/chase.js";
import { Figure } from "../extension/figure.js";
import { GRADIENT, getLook, SHADOW, setLook } from "../extension/look.js";
import { colorOf, PHASES } from "../extension/phases.js";
import { Cairo, desktop } from "./gnome.js";

const ARROW_SIZE = 20;
const POINTER_SIZE = 24;
// Room for the shadow of the largest arrow, in pixels.
const MARGIN = 30;
const CANVAS_SIZE = 120;
const MOVEMENTS = { Calm: 6, Medium: 9, Lively: 13 };
// The accent colours of GNOME.
const ACCENTS = {
  Blue: "#3584e4",
  Teal: "#2190a4",
  Green: "#3a944a",
  Yellow: "#c88800",
  Orange: "#ed5b00",
  Red: "#e62d42",
  Pink: "#d56199",
  Purple: "#9141ac",
  Slate: "#6f8396",
};
// The accent colour that is set in GNOME. The page follows it until another one
// is picked.
const SYSTEM = "As in GNOME";
// Machado, Oliveira and Fernandes: A Physiologically-based Model for Simulation
// of Color Vision Deficiency, 2009.
const GRAY = [0.2126, 0.7152, 0.0722];
const VISIONS = {
  "Full color vision": [
    [1, 0, 0],
    [0, 1, 0],
    [0, 0, 1],
  ],
  "No red cones": [
    [0.152286, 1.052583, -0.204868],
    [0.114503, 0.786281, 0.099216],
    [-0.003882, -0.048116, 1.051998],
  ],
  "No green cones": [
    [0.367322, 0.860646, -0.227968],
    [0.280085, 0.672501, 0.047413],
    [-0.01182, 0.04294, 0.968881],
  ],
  "No blue cones": [
    [1.255528, -0.076749, -0.178779],
    [-0.078411, 0.930809, 0.147602],
    [0.004733, 0.691367, 0.3039],
  ],
  "No color at all": [GRAY, GRAY, GRAY],
};

const get = (id) => document.getElementById(id);
const app = { shadow: { ...SHADOW }, tip: GRADIENT.tip };
let phase = "listening";
const figure = new Figure(null, { queue_repaint: paint });
let systemAccent = await askForAccent();

async function askForAccent() {
  try {
    return await (await fetch("/accent")).text();
  } catch {
    return "";
  }
}

function fill(id, names, chosen = names[0]) {
  get(id).replaceChildren(
    ...names.map(
      (name) => new Option(name, name, name === chosen, name === chosen),
    ),
  );
}

function paint() {
  const canvas = get("shape");
  canvas.width = canvas.height = CANVAS_SIZE * devicePixelRatio;
  canvas.style.width = `${CANVAS_SIZE}px`;
  const cr = new Cairo(canvas);
  cr.scale(devicePixelRatio, devicePixelRatio);
  cr.translate(MARGIN, MARGIN);
  figure.draw(cr, ARROW_SIZE * getLook().size, colorOf(phase, getLook()));
}

function show() {
  const value = (id) => Number(get(id).value);
  for (const input of document.querySelectorAll("[type=range]"))
    input.previousElementSibling.value = input.value + input.dataset.unit;

  SHADOW.fill = Math.min(1, (app.shadow.fill * value("shadow")) / 100);
  SHADOW.outline = (app.shadow.outline * value("shadow")) / 100;
  SHADOW.spread = value("softness") / 100;
  GRADIENT.tip = value("gradient") / 100;
  SPRING.eagerness = MOVEMENTS[get("movement").value];
  desktop.accent = ACCENTS[get("accent").value] ?? systemAccent;
  setLook(value("size"), true, true);

  figure.show(PHASES[phase].shape ?? "arrow");
  paint();

  get("arrow").classList.toggle(
    "pulse",
    figure.shape === "arrow" && (PHASES[phase].pulse ?? false),
  );
  for (const button of get("phases").children)
    button.setAttribute("aria-pressed", button.value === phase);

  get("same").style.background = desktop.accent;
  const vision = get("vision");
  const rows = VISIONS[vision.value].map((row) => `${row.join(" ")} 0 0`);
  get("matrix").setAttribute("values", `${rows.join(" ")} 0 0 0 1 0`);
  get("desktop").style.filter = vision.selectedIndex ? "url(#filter)" : "";
}

for (const [name, { text }] of Object.entries(PHASES)) {
  const button = Object.assign(document.createElement("button"), {
    type: "button",
    value: name,
    textContent: text,
  });
  button.addEventListener("click", () => {
    phase = name;
    show();
  });
  get("phases").append(button);
}
fill(
  "movement",
  Object.keys(MOVEMENTS),
  Object.keys(MOVEMENTS).find((name) => MOVEMENTS[name] === SPRING.eagerness),
);
fill(
  "accent",
  systemAccent ? [SYSTEM, ...Object.keys(ACCENTS)] : Object.keys(ACCENTS),
);
if (systemAccent) {
  setInterval(async () => {
    const accent = document.hidden ? "" : await askForAccent();
    if (accent && accent !== systemAccent) {
      systemAccent = accent;
      show();
    }
  }, 1000);
}
fill("vision", Object.keys(VISIONS));
// As the default values, so that the reset button brings them back.
get("softness").defaultValue = SHADOW.spread * 100;
get("gradient").defaultValue = GRADIENT.tip * 100;
get("form").addEventListener("input", show);
get("form").addEventListener("reset", () => setTimeout(show));
get("copy").addEventListener("click", async () => {
  await navigator.clipboard.writeText(
    Object.entries({ SHADOW, GRADIENT, SPRING })
      .map(([name, values]) => `${name} = ${JSON.stringify(values)}`)
      .join("\n"),
  );
  get("copy").textContent = "Copied";
  setTimeout(() => {
    get("copy").textContent = "Copy the values";
  }, 2000);
});
addEventListener("resize", show);
// Stands for a voice that speaks in syllables, with a pause now and then.
setInterval(() => {
  const seconds = performance.now() / 1000;
  figure.hear(
    seconds % 4 > 3
      ? 0
      : Math.abs(Math.sin(6 * seconds)) * (0.6 + 0.4 * Math.sin(1.7 * seconds)),
  );
}, 40);

const { width, height } = get("desktop").getBoundingClientRect();
const pointer = { x: width / 8, y: height / 2 };
const goal = () => ({
  x: pointer.x + BESIDE.right * POINTER_SIZE,
  y: pointer.y + BESIDE.down * POINTER_SIZE,
});
let place = goal();
function move(x, y) {
  place = { x, y };
  get("arrow").style.transform =
    `translate(${Math.round(x) - MARGIN}px, ${Math.round(y) - MARGIN}px)`;
}
const chase = new Chase(null, goal, move);
addEventListener("pointermove", (event) => {
  const { left, top } = get("desktop").getBoundingClientRect();
  Object.assign(pointer, { x: event.clientX - left, y: event.clientY - top });
  chase.run(place);
});
move(place.x, place.y);
show();
