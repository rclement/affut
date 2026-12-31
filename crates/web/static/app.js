// Plain ES module, no build step. Camera text only ever goes through textContent.

const $ = (selector) => document.querySelector(selector);

function element(tag, props = {}, ...children) {
  const node = Object.assign(document.createElement(tag), props);
  node.append(...children);
  return node;
}

async function api(path, body) {
  const options = body === undefined ? {} : {
    method: "POST",
    headers: { "X-Birdcam": "1", "Content-Type": "application/json" },
    body: JSON.stringify(body),
  };
  const response = await fetch(`/api/${path}`, options);
  const data = await response.json();
  if (!response.ok) throw new Error(data.error);
  return data;
}

let noteTimer;
function say(text, failed = false) {
  for (const node of document.querySelectorAll(".note")) {
    node.textContent = text;
    node.classList.toggle("failed", failed);
  }
  clearTimeout(noteTimer);
  if (text) noteTimer = setTimeout(() => say(""), failed ? 10000 : 4000);
}

/** Run an action and report how it went. */
async function run(label, action) {
  say(`${label}…`);
  try {
    await action();
    say(`${label}: done`);
  } catch (error) {
    say(`${label}: ${error.message}`, true);
  }
}

const app = $("#app");
const video = $("#video");
const panels = [$("#files-panel"), $("#settings-panel")];

const state = {
  connected: false,
  info: {},
  missed: 0,
  /** idle, starting, playing, reconnecting or failed */
  live: "idle",
  /** You stopped the picture: it stays off until you start it. */
  paused: false,
  cardRecording: false,
  /** Bluetooth: idle, searching, waking, awake, off or failed */
  wake: "idle",
  wakeError: "",
};

// ---- the remembered camera ----

const saved = {
  get camera() { return localStorage.getItem("camera"); },
  set camera(value) { value ? localStorage.setItem("camera", value) : localStorage.removeItem("camera"); },
  get network() { return localStorage.getItem("network") ?? "CAM_…"; },
};

// ---- drawing ----

function render() {
  const watching = state.connected || state.live === "playing" || state.live === "reconnecting";
  app.classList.toggle("watching", watching);
  $("#picture").hidden = !watching;
  $("#guide").hidden = watching;
  if (!watching && document.fullscreenElement) document.exitFullscreen();

  $("#dot").classList.toggle("up", state.connected);
  $("#dot").ariaLabel = state.connected ? "Connected" : "Not connected";
  $("#offline").hidden = state.connected;
  $("#disconnect").hidden = !state.connected;

  const level = state.connected ? state.info.battery_level : null;
  const battery = $("#battery");
  battery.hidden = !level;
  battery.className = level ?? "";
  battery.title = `Camera battery: ${level}`;
  // Words only when it needs your attention.
  $("#battery-word").textContent = level === "low" ? "Low" : level === "empty" ? "Empty" : "";

  const playing = state.live === "playing";
  const busy = state.live === "starting" || state.live === "reconnecting";
  $("#paused").hidden = !state.paused;
  $("#loading").hidden = state.paused || !busy;
  $("#loading-text").textContent = state.live === "reconnecting" ? "Reconnecting…" : "";
  $("#failed").hidden = state.paused || state.live !== "failed";
  if (!playing) $("#pause").hidden = true;

  const recording = recorder !== null;
  $("#shutter").disabled = !playing;
  $("#record").disabled = !playing;
  $("#record").classList.toggle("on", recording);
  $("#record").title = recording ? "Stop recording" : "Record video";
  // Leaving would end the recording.
  for (const id of ["#open-files", "#open-settings", "#disconnect"]) $(id).disabled = recording;

  const hasCard = state.connected && state.info.card_state !== undefined && state.info.card_state !== 0;
  $("#card").hidden = !hasCard;
  if (!hasCard) $("#card-menu").hidden = true;
  $("#card-record").textContent = state.cardRecording ? "Stop recording on the card" : "Record on the card";
  $("#card-recording").hidden = !state.cardRecording;

  renderGuide();
}

function renderGuide() {
  const known = saved.camera !== null;
  const awake = state.wake === "awake";
  const busy = state.wake === "searching" || state.wake === "waking";
  $("#choose").hidden = known;
  $("#steps").hidden = !known;
  $("#steps-title").textContent = awake ? "Now join its Wi-Fi" : "Connect to your camera";
  $("#step-wake").classList.toggle("done", awake);
  $("#network").textContent = saved.network;
  $("#wake").textContent = awake ? "Wake again" : "Wake camera";
  $("#wake").disabled = busy;
  $("#scan").disabled = busy;
  $("#off").disabled = busy || !known;
  $("#forget-2").disabled = !known;
  $("#wake-status").textContent = {
    searching: "Searching over Bluetooth…",
    waking: "Talking to the camera…",
    off: "The camera's Wi-Fi is turning off.",
    failed: state.wakeError,
  }[state.wake] ?? "";
}

// ---- status ----

async function refreshStatus() {
  let status;
  try {
    status = await api("status");
  } catch {
    status = { connected: false };
  }
  // One missed answer is not a lost camera.
  state.missed = status.connected ? 0 : state.missed + 1;
  const connected = status.connected || (state.connected && state.missed < 2);
  const appeared = connected && !state.connected;
  const lost = !connected && state.connected;
  state.connected = connected;
  if (status.info) {
    state.info = status.info;
    if (status.info.ssid) localStorage.setItem("network", status.info.ssid);
    showInfo();
  }
  if (lost) {
    stopLive();
    state.cardRecording = false;
    // Gone: the next connection starts the picture again.
    if (state.wake === "off") state.paused = false;
  }
  render();
  if (appeared) startLive();
}

function showInfo() {
  const info = state.info;
  const level = info.battery_level;
  const rows = [
    ["Network", info.ssid],
    ["Firmware", info.firmware],
    ["Battery", level ? level[0].toUpperCase() + level.slice(1) : null],
    ["Card", info.card_state === 0 ? "None" : info.card_state],
  ];
  $("#info").replaceChildren(...rows.map(([name, value]) =>
    element("div", {}, element("dt", { textContent: name }), element("dd", { textContent: value ?? "?" }))));
}

// ---- live view ----

/** Changes on every start and stop, to drop late results. */
let generation = 0;
let drops = 0;
let playingSince = 0;

function startLive() {
  if (state.paused || !state.connected || document.hidden || panels.some((p) => p.open)) return;
  if (state.live === "playing" || state.live === "starting" || state.live === "reconnecting") return;
  drops = 0;
  openStream("starting");
}

async function openStream(as) {
  const wanted = ++generation;
  state.live = as;
  render();
  try {
    const links = await api("live");
    if (wanted !== generation) return;
    $("#rtsp").textContent = links.video;
    if (!links.ffmpeg) {
      drops = Infinity;
      throw new Error("ffmpeg not found. Start the server from nix-shell, or open the RTSP address in a player.");
    }
    await new Promise((resolve, reject) => {
      // MJPEG fires `load` with the first frame in most browsers.
      video.onload = resolve;
      video.onerror = () => reject(new Error("No video. See the server terminal."));
      video.src = `/api/live/mjpeg?t=${Date.now()}`;
    });
    if (wanted !== generation) return;
    video.onload = null;
    video.onerror = () => dropped("The video stopped.");
    state.live = "playing";
    playingSince = Date.now();
    render();
  } catch (error) {
    if (wanted === generation) dropped(error.message);
  }
}

/** Try again a few times, further apart each time, before showing why. */
function dropped(reason) {
  if (state.live === "playing" && Date.now() - playingSince > 60000) drops = 0;
  stopLive();
  if (drops >= 3) {
    state.live = "failed";
    $("#failed-text").textContent = reason;
  } else {
    state.live = "reconnecting";
    const wanted = generation;
    setTimeout(() => wanted === generation && openStream("reconnecting"), 1000 * 2 ** drops);
    drops += 1;
  }
  render();
}

function stopLive() {
  stopRecording();
  const open = video.hasAttribute("src");
  generation += 1;
  state.live = "idle";
  video.onload = video.onerror = null;
  video.removeAttribute("src");
  video.classList.remove("zoomed");
  if (open) api("live/stop", {}).catch(() => {});
}

function pause() {
  state.paused = true;
  stopLive();
  render();
}

$("#pause").addEventListener("click", pause);
$("#play").addEventListener("click", () => {
  state.paused = false;
  render();
  startLive();
});
$("#retry").addEventListener("click", () => {
  state.live = "idle";
  startLive();
});

let peek;
video.addEventListener("click", () => {
  if (state.live !== "playing") return;
  const full = app.classList.contains("full");
  // In full screen the same click brings all the buttons up, or clears them.
  const show = full ? !app.classList.toggle("bare") : $("#pause").hidden;
  $("#pause").hidden = !show;
  clearTimeout(peek);
  peek = setTimeout(() => { $("#pause").hidden = true; }, 3000);
});
video.addEventListener("dblclick", (event) => {
  const box = video.getBoundingClientRect();
  video.style.transformOrigin = `${event.clientX - box.left}px ${event.clientY - box.top}px`;
  video.classList.toggle("zoomed");
});

$("#full").addEventListener("click", () =>
  (document.fullscreenElement ? document.exitFullscreen() : app.requestFullscreen())
    .catch(() => say("This browser would not switch to full screen.", true)));
document.addEventListener("fullscreenchange", () => {
  app.classList.toggle("full", document.fullscreenElement !== null);
  app.classList.remove("bare");
  $("#full").title = document.fullscreenElement ? "Leave full screen" : "Full screen";
});

// ---- photos and video of the live picture, saved by the browser ----

function download(blob, extension) {
  const stamp = new Date().toISOString().replace(/[:.]/g, "-");
  const url = URL.createObjectURL(blob);
  element("a", { href: url, download: `birdcam-${stamp}.${extension}` }).click();
  setTimeout(() => URL.revokeObjectURL(url), 60000);
}

function canvasOfPicture() {
  return element("canvas", { width: video.naturalWidth, height: video.naturalHeight });
}

$("#shutter").addEventListener("click", () => {
  if (!video.naturalWidth) return say("No picture yet.", true);
  const canvas = canvasOfPicture();
  canvas.getContext("2d").drawImage(video, 0, 0);
  canvas.toBlob((blob) => {
    download(blob, "jpg");
    say("Photo saved.");
  }, "image/jpeg", 0.95);
});

let recorder = null;

function startRecording() {
  if (!window.MediaRecorder || !video.naturalWidth) return say("This browser cannot record the picture.", true);
  const canvas = canvasOfPicture();
  const context = canvas.getContext("2d");
  const draw = () => video.naturalWidth && context.drawImage(video, 0, 0);
  draw();
  // The server sends 12 pictures a second.
  const drawing = setInterval(draw, 1000 / 12);
  // H.264 first: it opens nearly everywhere.
  const type = ["video/mp4;codecs=avc1.42E01F", "video/mp4", "video/webm"].find((t) => MediaRecorder.isTypeSupported(t));
  const chunks = [];
  const started = Date.now();
  const clock = () => {
    const seconds = Math.floor((Date.now() - started) / 1000);
    $("#timer").textContent = `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
  };
  clock();
  const ticking = setInterval(clock, 500);
  recorder = new MediaRecorder(canvas.captureStream(12), type ? { mimeType: type } : {});
  recorder.ondataavailable = (event) => chunks.push(event.data);
  recorder.onstop = () => {
    clearInterval(drawing);
    clearInterval(ticking);
    const blob = new Blob(chunks, { type: chunks[0]?.type });
    if (!blob.size) return say("Nothing was recorded.", true);
    download(blob, blob.type.includes("mp4") ? "mp4" : "webm");
    say("Video saved.");
  };
  recorder.start(1000);
  $("#timer").hidden = false;
  render();
}

function stopRecording() {
  if (!recorder) return;
  recorder.stop();
  recorder = null;
  $("#timer").hidden = true;
  render();
}

$("#record").addEventListener("click", () => (recorder ? stopRecording() : startRecording()));

// ---- the camera's card ----

$("#card").addEventListener("click", (event) => {
  event.stopPropagation();
  $("#card-menu").hidden = !$("#card-menu").hidden;
  $("#card").ariaExpanded = String(!$("#card-menu").hidden);
});
document.addEventListener("click", () => {
  $("#card-menu").hidden = true;
  $("#card").ariaExpanded = "false";
});
$("#card-photo").addEventListener("click", () => run("Take photo on the card", () => api("photo", {})));
$("#card-record").addEventListener("click", () => {
  const on = !state.cardRecording;
  run(on ? "Record on the card" : "Stop recording on the card", async () => {
    await api("record", { on });
    state.cardRecording = on;
    render();
  });
});

// ---- Bluetooth ----

async function switchWifi(on) {
  if (state.wake === "waking" || !saved.camera) return false;
  state.wake = "waking";
  render();
  try {
    await api("wifi", { on, address: saved.camera });
    state.wake = on ? "awake" : "off";
  } catch (error) {
    state.wake = "failed";
    state.wakeError = error.message;
  }
  render();
  return state.wake !== "failed";
}

async function findCameras() {
  if (state.wake === "searching" || state.wake === "waking") return;
  state.wake = "searching";
  render();
  try {
    const found = await api("cameras");
    found.sort((a, b) => (b.rssi ?? -100) - (a.rssi ?? -100));
    $("#cameras").replaceChildren(...found.map((camera) => {
      // Roughly: -90 dBm is barely heard, -40 dBm is very close.
      const signal = element("meter", { min: -100, max: -40, low: -80, high: -65, optimum: -40, value: camera.rssi ?? -100 });
      const button = element("button", { title: camera.address }, element("span", { textContent: camera.name }), signal);
      button.addEventListener("click", () => {
        saved.camera = camera.address;
        switchWifi(true);
      });
      return element("li", {}, button);
    }));
    state.wake = found.length ? "idle" : "failed";
    state.wakeError = "No camera heard.";
  } catch (error) {
    state.wake = "failed";
    state.wakeError = error.message;
  }
  render();
}

function forget() {
  saved.camera = null;
  localStorage.removeItem("network");
  state.wake = "idle";
  $("#cameras").replaceChildren();
  render();
}

$("#scan").addEventListener("click", findCameras);
$("#wake").addEventListener("click", () => switchWifi(true));
$("#forget").addEventListener("click", () => {
  forget();
  findCameras();
});
$("#forget-2").addEventListener("click", forget);
$("#off").addEventListener("click", () => run("Turn Wi-Fi off", async () => {
  pause();
  if (!(await switchWifi(false))) throw new Error(state.wakeError);
}));

$("#disconnect").addEventListener("click", async () => {
  // Without a chosen camera there is nothing to talk to yet.
  if (!saved.camera) return openPanel($("#settings-panel"));
  if (!confirm("Turn the camera's Wi-Fi off?")) return;
  pause();
  say("Turning the camera off…");
  if (await switchWifi(false)) say("Sent. The Wi-Fi goes off in about 35 seconds.");
  else say(state.wakeError, true);
});

// ---- panels ----

function openPanel(panel) {
  // One thing at a time is easier on the camera.
  stopLive();
  render();
  panel.showModal();
  if (!state.connected) return;
  if (panel.id === "files-panel") run("Load files", loadFiles);
  else run("Load settings", loadSettings);
}

$("#open-files").addEventListener("click", () => openPanel($("#files-panel")));
$("#open-settings").addEventListener("click", () => openPanel($("#settings-panel")));
for (const panel of panels) {
  panel.addEventListener("close", () => {
    say("");
    startLive();
  });
  // A click on the dimmed background closes the panel.
  panel.addEventListener("click", (event) => {
    if (event.target === panel && event.offsetX < 0) panel.close();
  });
}

async function loadSettings() {
  const settings = await api("settings");
  $("#settings").replaceChildren(...settings.map((setting) => {
    const select = element("select", {}, ...setting.choices.map((choice) =>
      element("option", { value: choice.label, textContent: choice.label, selected: choice.value === setting.current })));
    select.addEventListener("change", () => run(`Set ${setting.key}`, async () => {
      try {
        await api("settings", { key: setting.key, value: select.value });
      } finally {
        await loadSettings();
      }
    }));
    const name = setting.key.replaceAll("_", " ").toLowerCase();
    return element("label", { className: "setting" }, element("span", { textContent: name }), select);
  }));
}

async function loadFiles() {
  const files = await api("files");
  const rows = files.map((file) => {
    const query = new URLSearchParams({ path: file.path });
    const remove = element("button", { textContent: "Delete", className: "link danger" });
    remove.addEventListener("click", () => {
      if (!confirm(`Delete ${file.name} from the card? This cannot be undone.`)) return;
      run(`Delete ${file.name}`, async () => {
        await api("files/delete", { path: file.path, confirm: true });
        await loadFiles();
      });
    });
    const size = file.size == null ? "" : `${(file.size / 1e6).toFixed(1)}\u00a0MB`;
    return element("li", {},
      element("img", { src: `/api/thumb?${query}`, alt: "", loading: "lazy" }),
      element("div", {},
        element("a", { href: `/api/download?${query}&inline=1`, target: "_blank", textContent: file.name }),
        element("small", { textContent: [file.time, size].filter(Boolean).join(" · ") })),
      element("div", { className: "actions" },
        element("a", { href: `/api/download?${query}`, textContent: "Download" }), remove));
  });
  $("#files").replaceChildren(...(rows.length ? rows : [element("p", { textContent: "No files", className: "dim" })]));
}

async function loadLog() {
  const all = $("#log-heartbeat").checked;
  const entries = (await api("log")).filter((e) => all || !e.url.endsWith("cmd=3036"));
  $("#log").textContent = entries.reverse().map((e) =>
    `#${e.seq} ${new Date(e.unix_ms).toLocaleTimeString()}  ${e.url}\n` +
    `→ ${e.http_status ?? "failed"} in ${e.latency_ms} ms\n${e.body.trim()}\n`).join("\n");
}

for (const button of document.querySelectorAll("[data-mode]")) {
  button.addEventListener("click", () =>
    run(`Switch to ${button.dataset.mode} mode`, () => api("mode", { mode: button.dataset.mode })));
}
$("#sync").addEventListener("click", () => run("Set camera clock", () => api("time-sync", {})));
$("#settings-reload").addEventListener("click", () => run("Load settings", loadSettings));
$("#files-reload").addEventListener("click", () => run("Load files", loadFiles));
$("#log-reload").addEventListener("click", () => run("Load wire log", loadLog));

$("#raw").addEventListener("submit", (event) => {
  event.preventDefault();
  const form = new FormData(event.target);
  const number = (name) => (form.get(name) ? Number(form.get(name)) : null);
  run("Send command", async () => {
    $("#reply").textContent = "";
    const { reply } = await api("raw", {
      cmd: number("cmd"),
      par: number("par"),
      str: form.get("str") || null,
      confirm: form.has("confirm"),
    });
    $("#reply").textContent = reply;
    await loadLog();
  });
});

function maintenance(action, value = "") {
  if (!confirm(`Run "${action}" on the camera? This may erase data or cut the connection.`)) return;
  run(action, () => api("maintenance", { action, value, confirm: true }));
}
for (const button of document.querySelectorAll("button[data-action]")) {
  button.addEventListener("click", () => maintenance(button.dataset.action));
}
for (const form of document.querySelectorAll("form[data-action]")) {
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    maintenance(form.dataset.action, new FormData(form).get("value"));
    form.reset();
  });
}

// ---- start ----

// A hidden tab should not keep the camera streaming.
document.addEventListener("visibilitychange", () => {
  if (document.hidden) stopLive();
  render();
  if (!document.hidden) startLive();
});

async function poll() {
  await refreshStatus();
  setTimeout(poll, 3000);
}

render();
poll();
// First see whether the camera is already reachable.
setTimeout(() => {
  if (state.connected) return;
  if (saved.camera) switchWifi(true);
  else findCameras();
}, 3000);
