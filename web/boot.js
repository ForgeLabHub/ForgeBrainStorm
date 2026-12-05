// ForgeBrainStorm browser bootstrap.
//
// This file contains no application rules. It loads the Rust client compiled to
// WebAssembly, forwards DOM events as messages and performs the effects the
// client returns (WebSocket frames, HTTP requests, navigation, sounds,
// preferences). Everything that decides what the page shows lives in Rust
// (`crates/frontend`), and everything that decides what may happen lives on the
// server (`crates/app`). If this script is disabled the page still renders —
// the server pre-renders it — and links still navigate; only live play stops.

const decoder = new TextDecoder();
const encoder = new TextEncoder();

const state = {
  wasm: null,
  socket: null,
  queue: [],
  sounds: new Map(),
  soundOn: true,
  volume: 0.7,
  lastFocus: null,
  announce: null,
  lastHtml: "",
};

// ── wasm boundary ─────────────────────────────────────────

async function loadWasm() {
  const response = await fetch("/wasm/forgebrain_frontend.wasm", { cache: "no-cache" });
  if (!response.ok) throw new Error("wasm fetch failed: " + response.status);
  const module = await WebAssembly.instantiateStreaming(response, {});
  state.wasm = module.instance.exports;
  state.announce = document.querySelector("[aria-live]");
}

function callWasm(json) {
  const { wasm } = state;
  const bytes = encoder.encode(json);
  const input = wasm.fb_alloc(bytes.length);
  new Uint8Array(wasm.memory.buffer, input, bytes.length).set(bytes);
  const handle = wasm.fb_handle(input, bytes.length);
  wasm.fb_free(input, bytes.length);
  const length = wasm.fb_len(handle);
  const text = decoder.decode(new Uint8Array(wasm.memory.buffer, handle, length));
  wasm.fb_release(handle);
  return JSON.parse(text);
}

function renderNow() {
  const { wasm } = state;
  const handle = wasm.fb_render();
  const length = wasm.fb_len(handle);
  const html = decoder.decode(new Uint8Array(wasm.memory.buffer, handle, length));
  wasm.fb_release(handle);
  return html;
}

// ── rendering ─────────────────────────────────────────────

const root = () => document.getElementById("app-root");

function applyFragment(html) {
  // Polling re-renders the same table every second; replacing identical HTML
  // would drop focus, scroll and any click that is in flight.
  if (html === state.lastHtml) return;
  state.lastHtml = html;
  const active = document.activeElement;
  const focusKey = active && active.dataset ? active.dataset.focusKey : null;
  const selection =
    active && typeof active.selectionStart === "number"
      ? [active.selectionStart, active.selectionEnd]
      : null;
  root().innerHTML = html;
  if (focusKey) {
    const next = root().querySelector(`[data-focus-key="${CSS.escape(focusKey)}"]`);
    if (next) {
      next.focus({ preventScroll: true });
      if (selection && typeof next.setSelectionRange === "function") {
        try {
          next.setSelectionRange(selection[0], selection[1]);
        } catch {
          /* inputs that do not support selection */
        }
      }
    }
  }
}

function send(message) {
  const reply = callWasm(JSON.stringify(message));
  if (typeof reply.html === "string") applyFragment(reply.html);
  for (const effect of reply.effects || []) run(effect);
  return reply;
}

// ── effects ───────────────────────────────────────────────

function run(effect) {
  switch (effect.kind) {
    case "ws":
      socketSend(effect.frame);
      break;
    case "http":
      http(effect);
      break;
    case "navigate":
      if (location.pathname !== effect.path) {
        history.pushState({ path: effect.path }, "", effect.path);
        document.title = "ForgeBrainStorm";
      }
      break;
    case "sound":
      play(effect.sound);
      break;
    case "store":
      try {
        localStorage.setItem(effect.key, effect.value);
      } catch {
        /* storage disabled: preferences stay in memory */
      }
      if (effect.key === "fb.sound") state.soundOn = effect.value !== "false";
      if (effect.key === "fb.volume") state.volume = Math.min(1, Number(effect.value) / 100 || 0);
      break;
    case "focus": {
      const target = root().querySelector(`[data-focus-key="${CSS.escape(effect.key)}"]`);
      if (target) target.focus({ preventScroll: true });
      break;
    }
    case "scroll": {
      const target = document.getElementById(effect.id);
      if (target) target.scrollIntoView({ block: "nearest", behavior: "smooth" });
      break;
    }
    case "title":
      document.title = effect.title;
      break;
    case "announce":
      if (state.announce) state.announce.textContent = effect.message;
      break;
    case "poll":
      // The Rust client schedules its own follow-up requests (the UNO table
      // polls for opponents' moves); the host only owns the timer.
      setTimeout(() => send({ kind: "action", action: effect.action }), Math.max(250, effect.ms || 1000));
      break;
    default:
      break;
  }
}

async function http(effect) {
  const headers = { Accept: "application/json" };
  const init = { method: effect.method, headers, credentials: "same-origin" };
  if (effect.body !== null && effect.body !== undefined) {
    headers["Content-Type"] = "application/json";
    headers["X-CSRF-Token"] = csrfToken();
    init.body = JSON.stringify(effect.body);
  } else if (effect.method !== "GET") {
    headers["X-CSRF-Token"] = csrfToken();
  }
  let status = 0;
  let body = null;
  try {
    const response = await fetch(effect.path, init);
    status = response.status;
    const text = await response.text();
    body = text ? JSON.parse(text) : null;
  } catch {
    status = 0;
  }
  send({ kind: "http", tag: effect.tag, status, body });
}

function csrfToken() {
  const match = document.cookie.match(/(?:^|; )fb_csrf=([^;]+)/);
  return match ? decodeURIComponent(match[1]) : "";
}

// ── websocket ─────────────────────────────────────────────

function socketSend(frame) {
  if (!frame) return;
  if (state.socket && state.socket.readyState === WebSocket.OPEN) {
    state.socket.send(JSON.stringify(frame));
  } else {
    // Reconnect in progress: keep the frame until the socket is open.
    state.queue.push(frame);
    connect();
  }
}

function connect() {
  if (state.socket && (state.socket.readyState === WebSocket.OPEN || state.socket.readyState === WebSocket.CONNECTING)) {
    return;
  }
  const scheme = location.protocol === "https:" ? "wss" : "ws";
  const socket = new WebSocket(`${scheme}://${location.host}/ws`);
  state.socket = socket;
  socket.addEventListener("open", () => {
    const pending = state.queue.splice(0);
    for (const frame of pending) socket.send(JSON.stringify(frame));
    // Re-join the room after a reconnect: the server seats us again by account.
    const room = roomFromPath();
    if (room) socket.send(JSON.stringify({ type: "join_room", data: { code: room } }));
  });
  socket.addEventListener("message", (event) => {
    let frame;
    try {
      frame = JSON.parse(event.data);
    } catch {
      return;
    }
    send({ kind: "frame", frame });
  });
  socket.addEventListener("close", () => {
    state.socket = null;
    // Exponential backoff, capped; the UI stays usable while offline.
    const delay = Math.min(8000, 500 * 2 ** (state.retries = (state.retries || 0) + 1));
    setTimeout(connect, delay);
  });
  socket.addEventListener("open", () => {
    state.retries = 0;
  });
}

function roomFromPath() {
  const match = location.pathname.match(/^\/room\/([A-Za-z0-9]{4,8})$/);
  return match ? match[1].toUpperCase() : null;
}

// ── audio ─────────────────────────────────────────────────

function play(id) {
  if (!state.soundOn) return;
  let audio = state.sounds.get(id);
  if (!audio) {
    audio = new Audio(`/public/sounds/${id}.ogg`);
    audio.preload = "auto";
    state.sounds.set(id, audio);
  }
  try {
    audio.currentTime = 0;
    audio.volume = state.volume;
    const promise = audio.play();
    if (promise && promise.catch) promise.catch(() => {});
  } catch {
    /* autoplay blocked until the first gesture */
  }
}

// ── events ────────────────────────────────────────────────
//
// One delegated listener per event type: the DOM is replaced on every render, so
// per-element listeners would leak.

document.addEventListener("click", (event) => {
  const target = event.target.closest("[data-action]");
  if (!target) return;
  const action = target.dataset.action;
  if (!action) return;
  // A control may carry a payload (which lobby mode a card stands for).
  const value = target.dataset.value || "";
  // Let modified clicks open links normally.
  if (event.metaKey || event.ctrlKey || event.shiftKey || event.button !== 0) return;
  if (target.tagName === "A" && action.startsWith("nav:")) {
    event.preventDefault();
    const path = action.slice(4);
    history.pushState({ path }, "", path);
    send({ kind: "path", path });
    return;
  }
  event.preventDefault();
  if (action.startsWith("nav:")) {
    const path = action.slice(4);
    history.pushState({ path }, "", path);
    send({ kind: "path", path });
    return;
  }
  send({ kind: "action", action, value });
});

document.addEventListener("input", (event) => {
  const target = event.target;
  if (!target.dataset || !target.dataset.field) return;
  send({ kind: "input", field: target.dataset.field, value: target.value });
});

document.addEventListener("change", (event) => {
  const target = event.target;
  if (!target.dataset || !target.dataset.field) return;
  if (target.type === "checkbox" || target.type === "radio") {
    send({ kind: "input", field: target.dataset.field, value: target.checked ? "true" : "false" });
  }
});

document.addEventListener("submit", (event) => {
  event.preventDefault();
  const form = event.target;
  const name = form.dataset.form || "login";
  send({ kind: "submit", form: name });
});

document.addEventListener("keydown", (event) => {
  // Number keys answer while a question is live; Escape closes overlays.
  if (event.key === "Escape") {
    send({ kind: "action", action: "powers.close" });
    return;
  }
  if (!/^[1-6]$/.test(event.key)) return;
  const active = document.activeElement;
  if (active && ["INPUT", "TEXTAREA"].includes(active.tagName)) return;
  send({ kind: "action", action: `answer:${Number(event.key) - 1}` });
});

window.addEventListener("popstate", () => {
  send({ kind: "path", path: location.pathname });
});

let resizeTimer = 0;
window.addEventListener("resize", () => {
  clearTimeout(resizeTimer);
  resizeTimer = setTimeout(() => {
    send({ kind: "resize", width: innerWidth, height: innerHeight });
  }, 120);
});

// ── boot ──────────────────────────────────────────────────

function storedSettings() {
  const read = (key, fallback) => {
    try {
      return localStorage.getItem(key) ?? fallback;
    } catch {
      return fallback;
    }
  };
  send({ kind: "resize", width: innerWidth, height: innerHeight });
  send({ kind: "stored", key: "fb.sound", value: read("fb.sound", "true") });
  send({ kind: "stored", key: "fb.volume", value: read("fb.volume", "70") });
  send({ kind: "stored", key: "fb.reduced_motion", value: read("fb.reduced_motion", "false") });
  const favourites = read("fb.favourites", "[]");
  try {
    send({ kind: "stored", key: "fb.favourites", value: JSON.parse(favourites) });
  } catch {
    /* ignore a corrupted preference */
  }
}

async function main() {
  try {
    await loadWasm();
  } catch (error) {
    console.warn("client unavailable, staying on the server-rendered page", error);
    return;
  }
  const boot = document.getElementById("boot-data");
  let payload = {};
  try {
    payload = JSON.parse(boot ? boot.textContent : "{}");
  } catch {
    payload = {};
  }
  send({ kind: "boot", path: location.pathname, payload });
  storedSettings();
  // Render the server state once so hydration is visible even before a socket.
  applyFragment(renderNow());
  connect();
  // Reduced motion follows the OS unless the user overrode it.
  if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
    document.documentElement.dataset.motion = "reduced";
  }
}

main();
