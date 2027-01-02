// What Cresco can be doing, and how the arrow and the top bar show it.

// `null` stands for the icon of Cresco, `microphone` for the one that fits
// the volume, and `bars` for bars that move like a voice. `shape` is what the
// arrow turns into, see figure.js.
export const PHASES = {
  idle: { text: "Ready", icon: null },
  listening: {
    text: "Listening",
    icon: "microphone",
    shape: "wave",
    isMicrophoneOn: true,
  },
  thinking: {
    text: "Thinking",
    icon: "content-loading-symbolic",
    shape: "ring",
    pulse: true,
  },
  speaking: { text: "Speaking", icon: "bars" },
  // The answer appears only as text.
  answering: { text: "Answering", icon: null },
  waiting: {
    text: "Waiting for your click",
    icon: "input-mouse-symbolic",
    pulse: true,
  },
  waitingForScroll: {
    text: "Waiting for you to scroll",
    icon: "input-mouse-symbolic",
    pulse: true,
  },
  waitingForKeys: {
    text: "Waiting for you to type",
    icon: "input-keyboard-symbolic",
    pulse: true,
  },
  waitingForEnd: {
    text: "Waiting until it has finished",
    icon: "content-loading-symbolic",
    pulse: true,
  },
  dictating: {
    text: "Listening to your dictation",
    icon: "document-edit-symbolic",
    shape: "wave",
    isMicrophoneOn: true,
  },
  writing: {
    text: "Writing it down",
    icon: "input-keyboard-symbolic",
    shape: "ring",
    pulse: true,
  },
};

// GNOME's orange for a microphone that is on.
const MICROPHONE_COLOR = [0.9, 0.38, 0];

/** The colour of the arrow: the desktop's, unless the microphone is on. */
export const colorOf = (phase, look) =>
  PHASES[phase].isMicrophoneOn ? MICROPHONE_COLOR : look.rgb;
