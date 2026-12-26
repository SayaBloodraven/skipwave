"use strict";

const SN_WINDOW = 300;
const NOTABLE = new Set(["connected", "disconnected", "pending", "cancel_pending", "link_registered",
  "registered", "unencrypted_link", "line"]);
const NOTICES = { timed_out: "Link timed out", unable_to_connect: "Unable to connect" };
// Monitor records shown with the events; the rest (every control frame and data block) with the host protocol.
const MONITOR_EVENTS = new Set(["header", "link_end", "cq", "payload", "kiss", "unproto"]);

let control = false;
let tuning = false;
let driveHeld = false;
let mode = "hf";
let restartAfterSave = false;
let settingsDirty = false;
let latestTs = 0;
let snPoints = [];
let heardSeen = null;
let verbosity = Number(pref.get("xara.verbosity", "0"));
const log = new LogView($("log"), 2000, 600);
log.filter = (e) => e.level <= verbosity;
let monDetail = Number(pref.get("xara.monitor_detail", "0"));
const mlog = new LogView($("mlog"), 2000, 600);
mlog.filter = (e) => e.level <= monDetail;
$("mon-detail").value = String(monDetail);
const rxtext = new LogView($("rxtext"), 2000, 600);
// Received text: link markers, other stations' links (dashes), CQs and data.
function rxClass(text) {
  if (text.startsWith("— connected")) return "connected";
  if (text.startsWith("— disconnected") || / ended \(/.test(text)) return "disconnected";
  if (text.startsWith("— ")) return "header";
  if (text.startsWith("[")) return "trace";
  return "";
}
$("mon-detail").addEventListener("change", (e) => {
  monDetail = Number(e.target.value);
  pref.set("xara.monitor_detail", String(monDetail));
  mlog.render();
});
const rx = meter("rx", true), tx = meter("tx"), needle = gauge("gauge");
const afcGauge = afcDial("afc-gauge"), speedGauge = speedDial("speed-gauge");
let gaugesOn = pref.get("xara.link_gauges", "on") !== "off";
const showGauges = () => {
  $("link-gauges").hidden = !gaugesOn;
  document.querySelector(".card.link").classList.toggle("with-gauges", gaugesOn);
  $("gauges-on").checked = gaugesOn;
};
showGauges();
$("gauges-on").addEventListener("change", (e) => {
  gaugesOn = e.target.checked;
  pref.set("xara.link_gauges", gaugesOn ? "on" : "off");
  showGauges();
});
let needleOn = pref.get("xara.needle", "on") !== "off";
const showMeters = () => {
  $("gauge").hidden = !needleOn;
  $("bars").hidden = needleOn;
  $("needle-on").checked = needleOn;
};
showMeters();
$("needle-on").addEventListener("change", (e) => {
  needleOn = e.target.checked;
  pref.set("xara.needle", needleOn ? "on" : "off");
  showMeters();
});

$("verbosity").value = String(verbosity);
$("verbosity").addEventListener("change", (e) => {
  verbosity = Number(e.target.value);
  pref.set("xara.verbosity", String(verbosity));
  log.render();
});

const { conn, wf } = waterfallPage("xara.waterfall", handle);
const send = (cmd) => conn.send(cmd);

function handle(m) {
  switch (m.t) {
    case "hello":
      $("mode").textContent = m.mode.toUpperCase();
      control = m.control;
      mode = m.mode;
      $("controls").hidden = !control;
      $("locked").hidden = !m.locked;
      $("drive").min = String(m.drive_min);
      meterFloor = m.meter_floor;
      if (control) {
        send("SETTINGS ?");
        send("DEVICES ?");
      }
      snPoints = [];
      log.reset();
      mlog.reset();
      rxtext.reset();
      $("rxtext-none").hidden = false;
      $("rxtext").hidden = true;
      wf.reset(m.span);
      break;
    case "waterfall":
      wf.config(m);
      break;
    case "status":
      status(m);
      break;
    case "host":
      if (m.kind === "sn") addSn(m.ts, m.sn);
      log.add({ ts: m.ts, cls: m.kind, text: m.line, level: NOTABLE.has(m.kind) ? 0 : 1 });
      break;
    case "notice":
      log.add({ ts: m.ts, cls: "notice", text: NOTICES[m.kind] || m.kind, level: 0 });
      break;
    case "settings":
      showSettings(m);
      break;
    case "devices":
      fillDevices($("set-form").elements.capture, m.capture);
      fillDevices($("set-form").elements.playback, m.playback);
      break;
    case "settings_result":
      settingsResult(m);
      break;
    case "control":
      if (m.what === "restart") {
        setMsg(m.ok ? "Restarting…" : "Restart refused: the modem is busy.", !m.ok);
      }
      log.add({
        ts: m.ts ?? latestTs,
        cls: m.ok ? "control" : "notice",
        text: `UI ${m.what}${m.ok ? "" : " refused" + (m.reason ? `: ${m.reason}` : "")}`,
        level: 0,
      });
      break;
    case "trace":
      log.add({ ts: m.ts, cls: "trace", text: m.text, level: 2 });
      break;
    case "constellation":
      cst = { ok: m.ok, shape: m.shape, from: m.from, sn: m.sn, p: m.p, ts: m.ts };
      drawCst();
      break;
    case "received":
      $("rxtext-none").hidden = true;
      $("rxtext").hidden = false;
      rxtext.add({ ts: m.ts, cls: rxClass(m.text), text: m.text.replace(/^\n|\n$/g, ""), level: 0 });
      break;
    case "monitor":
      mlog.add({ ts: m.ts, cls: m.rec.t, text: `${m.bw}  ${m.text}`, level: MONITOR_EVENTS.has(m.rec.t) ? 0 : 1 });
      break;
  }
}

function status(s) {
  conn.alive();
  latestTs = s.ts;
  log.setOffset(Date.now() / 1000 - s.ts);
  mlog.setOffset(Date.now() / 1000 - s.ts);
  rxtext.setOffset(Date.now() / 1000 - s.ts);

  $("calls").textContent = s.calls.join(" ");
  $("mode").textContent = `${mode.toUpperCase()} ${/^\d+$/.test(s.bw) ? s.bw + " Hz" : s.bw}`;

  const st = $("state");
  st.textContent = s.state === "Listen" ? "Idle" : s.state;
  st.className = "state " + (s.state === "Listen" ? "idle" : s.state === "Calling" ? "calling" : "linked");
  $("peer").textContent = s.peer ? `⇄ ${s.peer}` : "";

  const linked = s.state !== "Listen";
  $("level").textContent = linked ? s.level : "-";
  $("bps").textContent = s.bitrate ? s.bitrate.bps : "-";
  $("dir").textContent = s.bitrate ? (s.bitrate.tx ? "bps TX" : "bps RX") : "";
  $("sn").textContent = s.sn === null ? "-" : s.sn.toFixed(1);
  $("afc").textContent = s.afc === null ? "-" : (s.afc > 0 ? "+" : "") + s.afc.toFixed(1);
  afcGauge(s.afc);
  speedGauge(s.bw, s.bitrate ? s.bitrate.level : linked ? s.level : null, s.bitrate);
  $("tries").textContent = `${s.attempts} / ${s.retries}`;
  $("buffer").textContent = s.buffer;
  $("modulation").textContent = linked && s.modulation ? s.modulation : "-";
  showHeard(s.heard);

  wf.ptt = s.ptt;
  wf.setPassband(s.passband[0], s.passband[1]);
  wf.setOffset(s.following ? s.afc : null);
  if (control) controls(s);
  $("ptt").classList.toggle("on", s.ptt);
  $("busy").classList.toggle("on", s.busy);
  $("clip").classList.toggle("on", s.rx.clip > 0);
  rx(s.rx);
  tx(s.tx);
  needle(s.ptt || s.tuning, s.rx, s.tx);
  drawSn();
}

function cell(text, cls) {
  const td = document.createElement("td");
  td.textContent = text;
  if (cls) td.className = cls;
  return td;
}

function showHeard(list) {
  const on = list !== null && list !== undefined;
  $("monitor-card").hidden = !on;
  document.body.classList.toggle("has-monitor", on);
  if (!list) return;
  const same = heardSeen !== null && list.length === heardSeen.length &&
    list.every((h, i) => ["name", "last", "count"].every((k) => h[k] === heardSeen[i][k]));
  if (same) return;
  heardSeen = list;
  $("heard-none").hidden = list.length > 0;
  $("heard").replaceChildren(...list.map((s) => {
    const tr = document.createElement("tr");
    const as = s.kinds.join(", ") + (s.bw ? ` ${s.bw}` : "");
    tr.append(cell(s.name, "mono"), cell(as), cell(log.clock(s.last)), cell(String(s.count), "n"));
    return tr;
  }));
}

function controls(s) {
  tuning = s.tuning;
  const t = $("tune");
  t.classList.toggle("on", s.tuning);
  t.textContent = s.tuning ? `Stop tune (${Math.ceil(s.tune_left)} s)` : "Tune";
  t.disabled = !s.tuning && (s.state !== "Listen" || s.ptt);
  $("abort").disabled = s.state === "Listen" && !s.tuning;
  if (!driveHeld) {
    $("drive").value = String(Math.round(s.drive));
    $("drive-val").textContent = `${s.drive.toFixed(0)} dB`;
  }
}

$("tune").addEventListener("click", () => send(tuning ? "TUNE OFF" : "TUNE ON"));
$("abort").addEventListener("click", () => send("ABORT"));
$("drive").addEventListener("pointerdown", () => { driveHeld = true; });
$("drive").addEventListener("input", (e) => {
  driveHeld = true;
  $("drive-val").textContent = `${e.target.value} dB`;
});
$("drive").addEventListener("change", (e) => {
  send(`DRIVE ${e.target.value}`);
  setTimeout(() => { driveHeld = false; }, 300);
});

function setMsg(text, bad) {
  const p = $("set-msg");
  p.textContent = text;
  p.classList.toggle("bad", !!bad);
}

function showSettings(m) {
  $("settings").hidden = false;
  $("set-path").textContent = m.available ? m.path : "";
  const err = $("set-error");
  err.hidden = !m.error;
  err.textContent = m.error || "";
  $("set-hf").hidden = mode !== "hf";
  $("set-fm").hidden = mode !== "fm";
  $("set-save").disabled = !m.available;
  $("set-reset").disabled = !m.available;
  if (!m.available) setMsg("Saving settings needs --state-dir, or running as a systemd service.", false);
  if (settingsDirty) return;
  for (const el of $("set-form").elements) {
    if (el.tagName === "SELECT") addOption(el, m.saved[el.name] || "");
    el.value = m.saved[el.name] || "";
    if (el.tagName === "INPUT") el.placeholder = m.values[el.name] || "";
    if (el.tagName === "SELECT") el.options[0].textContent = `command line (${m.values[el.name] || "default"})`;
  }
}

// A drop-down keeps a saved value it does not list (a device unplugged, or not listed yet).
function addOption(sel, value, missing) {
  if (!value || [...sel.options].some((o) => o.value === value)) return;
  sel.add(new Option(missing ? `${value} (not found)` : value, value));
}

// Fills a device drop-down: its first entry stays "command line (...)", then each device.
function fillDevices(sel, list) {
  const keep = sel.value;
  const opts = list.map((d) => new Option(d.desc && d.desc !== d.name ? d.desc : d.name, d.name));
  sel.replaceChildren(sel.options[0], ...opts);
  addOption(sel, keep, true);
  sel.value = keep;
}

function settingsResult(m) {
  setMsg(m.ok ? (m.what === "save" ? "Saved." : m.text) : `${m.what}: ${m.text}`, !m.ok);
  if (m.what !== "save" && m.what !== "reset") return;
  if (m.ok) {
    settingsDirty = false;
    if (restartAfterSave) send("RESTART");
  }
  restartAfterSave = false;
}

$("set-form").addEventListener("input", () => { settingsDirty = true; });
$("set-save").addEventListener("click", () => {
  const lines = [...$("set-form").elements]
    .filter((el) => !el.closest("[hidden]"))
    .map((el) => `${el.name} ${el.value.trim()}`);
  restartAfterSave = true;
  send(["SETTINGS SAVE", ...lines].join("\n"));
});
$("set-reset").addEventListener("click", () => {
  restartAfterSave = true;
  send("SETTINGS RESET");
});
$("set-devices").addEventListener("click", () => send("DEVICES ?"));

function addSn(ts, sn) {
  snPoints.push({ ts, v: sn });
  while (snPoints.length && snPoints[0].ts < ts - SN_WINDOW) snPoints.shift();
}

// The last received data frame's symbols, drawn as VARA does: two bands for FSK, two
// blobs on a diagonal for BPSK, four squares for QPSK, a grid for QAM; coloured by the
// frame's S/N, as VARA colours them (by its decode when the S/N is not known).
let cst = null;
// S/N (dB, as the monitor's lines show it) from which a frame is drawn yellow, and green.
const CST_YELLOW_DB = -16;
const CST_GREEN_DB = -10;

function cstColour(c) {
  if (c.sn == null) return c.ok ? "--good" : "--bad";
  return c.sn >= CST_GREEN_DB ? "--good" : c.sn >= CST_YELLOW_DB ? "--warn" : "--bad";
}
const CST_RANGE = 1.5;

function drawCst() {
  const c = $("cst");
  const dpr = window.devicePixelRatio || 1;
  const w = c.clientWidth, h = c.clientHeight;
  if (!w || !h) return;
  if (c.width !== Math.round(w * dpr) || c.height !== Math.round(h * dpr)) {
    c.width = Math.round(w * dpr);
    c.height = Math.round(h * dpr);
  }
  const g = c.getContext("2d");
  g.setTransform(dpr, 0, 0, dpr, 0, 0);
  g.clearRect(0, 0, w, h);
  const css = getComputedStyle(document.documentElement);
  // FSK: a line between the two bands. BPSK: a diagonal between its two points, which are
  // turned 45 degrees to lie across it. Otherwise a cross through the centre.
  const shape = cst ? cst.shape : "grid";
  g.strokeStyle = css.getPropertyValue("--accent");
  g.lineWidth = 1;
  g.beginPath();
  if (shape === "pair") {
    g.moveTo(0, h);
    g.lineTo(w, 0);
  } else {
    g.moveTo(0, h / 2 + 0.5);
    g.lineTo(w, h / 2 + 0.5);
  }
  if (shape === "grid") {
    g.moveTo(w / 2 + 0.5, 0);
    g.lineTo(w / 2 + 0.5, h);
  }
  g.stroke();
  const sn = cst && cst.sn != null ? ` · SN ${cst.sn >= 0 ? "+" : ""}${cst.sn.toFixed(1)}` : "";
  $("cst-state").textContent = cst ? `${cst.from ? cst.from + " · " : ""}${cst.ok ? "decoded" : "failed"}${sn}` : "";
  if (!cst) return;
  g.fillStyle = css.getPropertyValue(cstColour(cst));
  // FSK's points run left to right through the frame: across the whole box, as VARA's do.
  const sx = shape === "bands" ? (w / 2) * 0.96 : w / (2 * CST_RANGE), sy = h / (2 * CST_RANGE);
  const r = Math.SQRT1_2 / 100;
  for (let i = 0; i + 1 < cst.p.length; i += 2) {
    let px = cst.p[i] / 100, py = cst.p[i + 1] / 100;
    if (shape === "pair") [px, py] = [(cst.p[i] + cst.p[i + 1]) * r, (cst.p[i + 1] - cst.p[i]) * r];
    const x = w / 2 + px * sx, y = h / 2 - py * sy;
    g.fillRect(x - 1, y - 1, 2.5, 2.5);
  }
}

function drawSn() {
  lineChart($("sn-chart"), snPoints, latestTs, SN_WINDOW, -10, 30);
}

window.addEventListener("resize", () => { drawSn(); drawCst(); });
drawCst();
wf.drawAxis();
