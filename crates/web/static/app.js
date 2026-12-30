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

function say(text, failed = false) {
  const node = $("#message");
  node.textContent = text;
  node.classList.toggle("failed", failed);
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

async function refreshStatus() {
  let status;
  try {
    status = await api("status");
  } catch {
    status = { connected: false, error: "local server stopped" };
  }
  const link = $("#link");
  link.textContent = status.connected ? "connected" : "camera unreachable";
  link.classList.toggle("up", status.connected);
  const info = status.info ?? {};
  const rows = [
    ["Network", info.ssid],
    ["Firmware", info.firmware],
    ["Battery level", info.battery],
    ["Card", info.card_state === 0 ? "none" : info.card_state],
    ["Recording", info.recording],
  ];
  $("#info").replaceChildren(...rows.map(([name, value]) =>
    element("div", {}, element("dt", { textContent: name }), element("dd", { textContent: value ?? "?" }))));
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
    const remove = element("button", { textContent: "Delete" });
    remove.addEventListener("click", () => {
      if (!confirm(`Delete ${file.name} from the card? This cannot be undone.`)) return;
      run(`Delete ${file.name}`, async () => {
        await api("files/delete", { path: file.path, confirm: true });
        await loadFiles();
      });
    });
    return element("tr", {},
      element("td", {}, element("img", { src: `/api/thumb?${query}`, alt: "", loading: "lazy" })),
      element("td", {}, element("a", { href: `/api/download?${query}&inline=1`, target: "_blank", textContent: file.name })),
      element("td", { textContent: file.time ?? "" }),
      element("td", { textContent: file.size == null ? "" : `${(file.size / 1e6).toFixed(1)} MB` }),
      element("td", {}, element("a", { href: `/api/download?${query}`, textContent: "Download" })),
      element("td", {}, remove));
  });
  $("#files").replaceChildren(...(rows.length ? rows : [element("tr", {}, element("td", { textContent: "No files" }))]));
}

async function loadLog() {
  const all = $("#log-heartbeat").checked;
  const entries = (await api("log")).filter((e) => all || !e.url.endsWith("cmd=3036"));
  $("#log").textContent = entries.reverse().map((e) =>
    `#${e.seq} ${new Date(e.unix_ms).toLocaleTimeString()}  ${e.url}\n` +
    `→ ${e.http_status ?? "failed"} in ${e.latency_ms} ms\n${e.body.trim()}\n`).join("\n");
}

async function findCameras() {
  const found = await api("cameras");
  const items = found.map((camera) => {
    const toggle = (label, on) => {
      const button = element("button", { textContent: label });
      button.addEventListener("click", () =>
        run(`${label} ${camera.address}`, () => api("wifi", { on, address: camera.address })));
      return button;
    };
    // Roughly: -90 dBm is barely heard, -40 dBm is very close.
    const signal = element("meter", { min: -100, max: -40, low: -80, high: -65, optimum: -40, value: camera.rssi ?? -100 });
    return element("li", { className: "row" },
      element("code", { textContent: `${camera.name} ${camera.address}` }),
      signal,
      element("span", { textContent: camera.rssi == null ? "" : `${camera.rssi} dBm` }),
      toggle("Wake", true),
      toggle("WiFi off", false));
  });
  $("#cameras").replaceChildren(...(items.length ? items : [element("li", { textContent: "No camera heard" })]));
}

$("#scan").addEventListener("click", () => run("Find cameras", findCameras));

const video = $("#video");

function showVideo(on) {
  video.hidden = !on;
  $("#video-off").hidden = on;
}

async function stopLive() {
  video.removeAttribute("src");
  showVideo(false);
  await api("live/stop", {});
}

$("#live-start").addEventListener("click", () => run("Start live view", async () => {
  const links = await api("live");
  $("#rtsp").textContent = links.video;
  if (!links.ffmpeg) throw new Error("ffmpeg not found; start the server from nix-shell, or open the RTSP URL in a player");
  await new Promise((resolve, reject) => {
    // MJPEG fires `load` with the first frame in most browsers.
    video.onload = resolve;
    video.onerror = () => reject(new Error("no video; see the server terminal"));
    video.src = `/api/live/mjpeg?t=${Date.now()}`;
    showVideo(true);
  }).catch((error) => {
    showVideo(false);
    throw error;
  });
}));

$("#live-stop").addEventListener("click", () => run("Stop live view", stopLive));

$("#live-save").addEventListener("click", () => run("Save frame", async () => {
  if (!video.naturalWidth) throw new Error("start the live view first");
  const canvas = element("canvas", { width: video.naturalWidth, height: video.naturalHeight });
  canvas.getContext("2d").drawImage(video, 0, 0);
  const stamp = new Date().toISOString().replace(/[:.]/g, "-");
  element("a", { href: canvas.toDataURL("image/jpeg", 0.95), download: `birdcam-${stamp}.jpg` }).click();
}));

for (const button of document.querySelectorAll("[data-mode]")) {
  button.addEventListener("click", () =>
    run(`Switch to ${button.dataset.mode} mode`, () => api("mode", { mode: button.dataset.mode })));
}
$("#photo").addEventListener("click", () => run("Take photo", () => api("photo", {})));
$("#record-start").addEventListener("click", () => run("Start recording", () => api("record", { on: true })));
$("#record-stop").addEventListener("click", () => run("Stop recording", () => api("record", { on: false })));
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

// One after the other: the camera handles one request at a time anyway.
await refreshStatus();
await run("Load settings", loadSettings);
await run("Load files", loadFiles);
setInterval(refreshStatus, 15000);
