"use strict";

const $ = (id) => document.getElementById(id);
const FLOOR = -60;
let meterFloor = -Infinity;
// VARA's VU meter reads receive audio about 17.3 dB above its RMS level in dBFS (measured side by
// side with VARA HF 4.9.3), yellow below -34.5, green to -4.5, red above (where its label flickers between colours). The RX meters use its scale
// and zones, so a level set by either modem reads the same in the other.
const VU_OFFSET = 17.3, VU_MIN = -50, VU_MAX = 10;

const minus = (db) => (db < 0 ? `\u2212${-db}` : db > 0 ? `+${db}` : "0");
for (const el of document.querySelectorAll(".scale")) {
  const vu = el.classList.contains("vu");
  const ticks = vu ? [-50, -40, -30, -20, -10, 0, 10] : [-60, -45, -30, -15, 0];
  el.replaceChildren(...ticks.map((db, i) => {
    const s = document.createElement("span");
    s.textContent = minus(db) + (i < ticks.length - 1 || vu ? "" : " dBFS");
    return s;
  }));
}

const pref = {
  get(k, d) {
    try {
      const v = localStorage.getItem(k);
      return v === null ? d : v;
    } catch (e) {
      return d;
    }
  },
  set(k, v) {
    try { localStorage.setItem(k, v); } catch (e) {}
  },
};

function setConn(text, cls) {
  const c = $("conn");
  c.textContent = text;
  c.className = "conn " + cls;
}

function connection(on) {
  let ws = null, backoff = 1000, lastStatus = 0;
  const conn = {
    send(cmd) {
      if (ws && ws.readyState === WebSocket.OPEN) ws.send(cmd);
    },
    get open() {
      return !!ws && ws.readyState === WebSocket.OPEN;
    },
    alive() {
      lastStatus = performance.now();
      setConn("live", "up");
    },
  };
  function connect() {
    const proto = location.protocol === "https:" ? "wss:" : "ws:";
    ws = new WebSocket(`${proto}//${location.host}/ws`);
    ws.binaryType = "arraybuffer";
    ws.onopen = () => {
      backoff = 1000;
      on.open();
    };
    ws.onmessage = (m) => {
      if (typeof m.data !== "string") {
        on.binary(new Uint8Array(m.data));
        return;
      }
      let msg;
      try { msg = JSON.parse(m.data); } catch (e) { return; }
      on.message(msg);
    };
    ws.onclose = () => {
      setConn("offline", "");
      setTimeout(connect, backoff);
      backoff = Math.min(backoff * 2, 10000);
    };
  }
  setInterval(() => {
    if (conn.open && performance.now() - lastStatus > 2000) setConn("stale", "stale");
  }, 1000);
  connect();
  return conn;
}

function waterfallPage(key, message) {
  let wf = null;
  const conn = connection({
    open: () => wf.subscribe(),
    binary: (b) => wf.row(b),
    message,
  });
  wf = new Waterfall(conn, key);
  return { conn, wf };
}

// A needle dial: a scale lo..hi with coloured zones (good, warn or bad) or, with none, one
// track filled up to the needle; ticks every step; and a reading under the hub.
function dial(id, spec) {
  const el = $(id), NS = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(NS, "svg");
  svg.setAttribute("viewBox", "0 0 176 108");
  el.replaceChildren(svg);
  el.title = spec.title;
  const add = (tag, attrs, parent = svg) => {
    const e = document.createElementNS(NS, tag);
    for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v);
    parent.appendChild(e);
    return e;
  };
  const C = [88, 80], R = 66, { lo, hi } = spec;
  const at = (r, th) => [C[0] + r * Math.cos(th), C[1] - r * Math.sin(th)];
  const angle = (v) => Math.PI * (1 - Math.max(0, Math.min(1, (v - lo) / (hi - lo))));
  const path = (a, b, cls) => {
    const [x0, y0] = at(R, angle(a)), [x1, y1] = at(R, angle(b));
    return add("path", { d: `M${x0} ${y0} A${R} ${R} 0 0 1 ${x1} ${y1}`, class: cls });
  };
  if (spec.zones) for (const [a, b, z] of spec.zones) path(a, b, `zone ${z}`);
  else path(lo, hi, "zone track");
  const fill = spec.zones ? null : add("path", { class: "zone reached" });
  for (let v = lo; v <= hi + 1e-9; v += spec.step) {
    const th = angle(v), [x0, y0] = at(R + 5, th), [x1, y1] = at(R + 9, th), [tx, ty] = at(R + 21, th);
    add("line", { x1: x0, y1: y0, x2: x1, y2: y1, class: "tick" });
    add("text", { x: tx, y: ty + 3, class: "tick" }).textContent = lo < 0 ? minus(v) : String(v);
  }
  const needle = add("line", { x1: C[0], y1: C[1], x2: C[0], y2: C[1] - R, class: "needle" });
  add("circle", { cx: C[0], cy: C[1], r: 4, class: "hub" });
  const val = add("text", { x: C[0], y: C[1] + 20, class: "reading" });
  return (value, text) => {
    const v = value === null ? spec.rest : value;
    const [x, y] = at(R - 2, angle(v));
    needle.setAttribute("x2", x);
    needle.setAttribute("y2", y);
    if (fill) {
      const [x0, y0] = at(R, angle(lo)), [x1, y1] = at(R, angle(v));
      fill.setAttribute("d", value === null || v <= lo ? "" : `M${x0} ${y0} A${R} ${R} 0 0 1 ${x1} ${y1}`);
    }
    val.textContent = text;
  };
}

// How far the other station is off frequency, centre zero: left below, right above.
function afcDial(id) {
  const d = dial(id, {
    lo: -50, hi: 50, step: 25, rest: 0,
    zones: [[-50, -30, "warn"], [-30, 30, "good"], [30, 50, "warn"]],
    title: "How far the other station is off frequency, as the modem tracks it: straight up is spot on, left below, right above",
  });
  return (afc) => d(afc, afc === null ? "AFC -" : `AFC ${afc > 0 ? "+" : afc < 0 ? "\u2212" : ""}${Math.abs(afc).toFixed(1)} Hz`);
}

// The link's speed level, 1 up to the bandwidth's highest, with the bitrate under it.
function speedDial(id) {
  const made = {};
  return (bw, level, bitrate) => {
    const top = bw === "500" ? 13 : bw === "2300" ? 16 : 17;
    if (made.top !== top) {
      made.top = top;
      // Ticks that end on the top level: 1 4 7 10 13, 0 4 8 12 16, 1 5 9 13 17.
      const lo = top === 16 ? 0 : 1;
      made.d = dial(id, {
        lo, hi: top, step: (top - lo) / 4, rest: lo,
        title: "The link's speed level and bitrate: it climbs as conditions allow and drops back when they fade",
      });
    }
    const text = level === null ? "Speed -"
      : bitrate ? `L${level} \u00b7 ${bitrate.bps} bps ${bitrate.tx ? "\u2191" : "\u2193"}` : `L${level}`;
    made.d(level, text);
  };
}

// One needle gauge for both directions: the receive level on VARA's scale and zones, or while
// this station transmits, the TX level in dBFS, coloured as the TX bar is.
function gauge(id) {
  const el = $(id), NS = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(NS, "svg");
  svg.setAttribute("viewBox", "0 0 176 108");
  el.replaceChildren(svg);
  const add = (tag, attrs, parent = svg) => {
    const e = document.createElementNS(NS, tag);
    for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v);
    parent.appendChild(e);
    return e;
  };
  const C = [88, 80], R = 66;
  const at = (r, th) => [C[0] + r * Math.cos(th), C[1] - r * Math.sin(th)];
  const dial = add("g", {});
  const needle = add("line", { x1: C[0], y1: C[1], x2: C[0] - R, y2: C[1], class: "needle" });
  add("circle", { cx: C[0], cy: C[1], r: 4, class: "hub" });
  const hold = add("circle", { r: 2.5, class: "peak" });
  const val = add("text", { x: C[0], y: C[1] + 20, class: "reading" });
  const SCALES = {
    rx: { lo: VU_MIN, hi: VU_MAX, step: 10, shift: VU_OFFSET, zones: [[VU_MIN, -34.5, "warn"], [-34.5, -4.5, "good"], [-4.5, VU_MAX, "bad"]] },
    tx: { lo: FLOOR, hi: 0, step: 15, shift: 0, zones: [[FLOOR, -15, "good"], [-15, -4.8, "warn"], [-4.8, 0, "bad"]] },
  };
  let shown = null;
  const peak = { db: FLOOR, at: 0 };
  return (tx, mrx, mtx) => {
    const sc = SCALES[tx ? "tx" : "rx"], m = tx ? mtx : mrx;
    const angle = (v) => Math.PI * (1 - Math.max(0, Math.min(1, (v - sc.lo) / (sc.hi - sc.lo))));
    if (shown !== sc) {
      shown = sc;
      dial.replaceChildren();
      for (const [a, b, z] of sc.zones) {
        const [x0, y0] = at(R, angle(a)), [x1, y1] = at(R, angle(b));
        add("path", { d: `M${x0} ${y0} A${R} ${R} 0 0 1 ${x1} ${y1}`, class: `zone ${z}` }, dial);
      }
      for (let db = sc.lo; db <= sc.hi; db += sc.step) {
        const th = angle(db), [x0, y0] = at(R + 5, th), [x1, y1] = at(R + 9, th), [tx2, ty2] = at(R + 21, th);
        add("line", { x1: x0, y1: y0, x2: x1, y2: y1, class: "tick" }, dial);
        add("text", { x: tx2, y: ty2 + 3, class: "tick" }, dial).textContent = minus(db);
      }
      el.title = tx
        ? "The transmit audio level in dBFS; the needle shows RX again when transmitting stops"
        : "On VARA's scale (dBFS + 17.3): aim for the green, about -20; red is too hot. While transmitting it shows TX";
      peak.db = FLOOR;
    }
    const none = !m || m.rms <= meterFloor;
    const v = none ? sc.lo : m.rms + sc.shift;
    const [x, y] = at(R - 2, angle(v));
    needle.setAttribute("x2", x);
    needle.setAttribute("y2", y);
    const now = performance.now();
    if (m && (m.peak >= peak.db || now - peak.at > 1500)) {
      peak.db = m.peak;
      peak.at = now;
    }
    const [px, py] = at(R, angle(peak.db + sc.shift));
    hold.setAttribute("cx", px);
    hold.setAttribute("cy", py);
    const vu = Math.round(v);
    // Which level it shows goes with the reading, clear of the needle's path.
    val.textContent = (tx ? "TX " : "RX ") + (none ? "-" : tx ? `${m.rms.toFixed(1)} dBFS`
      : `${minus(vu)} dB \u00b7 ${v > -4.5 ? "too hot" : v < -34.5 ? "low" : "good"}`);
  };
}

// A level meter; with vu, on VARA's scale (see VU_OFFSET), else in dBFS.
function meter(id, vu = false) {
  const el = $(id);
  const [lo, hi, shift] = vu ? [VU_MIN, VU_MAX, VU_OFFSET] : [FLOOR, 0, 0];
  if (vu) el.title = "On VARA's scale (dBFS + 17.3): aim for the green, about -20; red is too hot";
  const hold = { db: FLOOR, at: 0 };
  const pct = (db) => Math.max(0, Math.min(100, (db + shift - lo) / (hi - lo) * 100));
  return (m) => {
    el.querySelector(".fill").style.clipPath = `inset(0 ${100 - pct(m.rms)}% 0 0)`;
    const now = performance.now();
    if (m.peak >= hold.db || now - hold.at > 1500) {
      hold.db = m.peak;
      hold.at = now;
    }
    el.querySelector(".hold").style.left = `calc(${pct(hold.db)}% - 2px)`;
    el.querySelector(".val").textContent =
      m.rms <= meterFloor ? "-" : vu ? `${minus(Math.round(m.rms + shift))} dB` : `${m.rms.toFixed(1)} dB`;
  };
}

function palette(stops) {
  const lut = new Uint8ClampedArray(256 * 3);
  for (let i = 0; i < 256; i++) {
    const x = i / 255;
    let k = 1;
    while (stops[k][0] < x) k++;
    const [x0, ...a] = stops[k - 1], [x1, ...b] = stops[k];
    const f = (x - x0) / (x1 - x0);
    for (let c = 0; c < 3; c++) lut[i * 3 + c] = a[c] + (b[c] - a[c]) * f;
  }
  return lut;
}

const PALETTE = palette([[0, 0, 0, 0], [0.22, 0, 0, 120], [0.45, 0, 120, 220], [0.62, 0, 220, 200],
  [0.75, 240, 230, 0], [0.88, 255, 70, 0], [1, 255, 255, 255]]);

class Waterfall {
  constructor(conn, key) {
    this.conn = conn;
    this.key = key;
    this.span = null;
    this.rowType = null;
    this.step = 0.5;
    this.passband = null;
    this.offset = null;
    this.drawn = false;
    this.ptt = false;
    this.img = null;
    this.clock = 0;
    this.stamps = [];
    this.on = pref.get(key, "on") !== "off";
    this.canvas = $("wf");
    $("wf-on").checked = this.on;
    $("wf-on").addEventListener("change", (e) => {
      this.on = e.target.checked;
      pref.set(key, this.on ? "on" : "off");
      this.subscribe();
    });
    document.addEventListener("visibilitychange", () => this.subscribe());
    $("wf-wrap").addEventListener("mousemove", (e) => {
      if (!this.span) return;
      const r = e.currentTarget.getBoundingClientRect();
      $("wf-cursor").textContent = `${Math.round((e.clientX - r.left) / r.width * this.span)} Hz`;
    });
    $("wf-wrap").addEventListener("mouseleave", () => { $("wf-cursor").textContent = ""; });
    window.addEventListener("resize", () => this.drawAxis());
  }

  subscribe() {
    document.querySelector(".wf").classList.toggle("off", !this.on);
    this.conn.send(this.on && !document.hidden ? "WATERFALL ON" : "WATERFALL OFF");
  }

  reset(span) {
    this.stamps = [];
    this.span = span;
    this.drawAxis();
  }

  config(m) {
    this.rowType = m.row;
    this.span = m.span;
    this.step = m.step;
    this.canvas.width = m.bins;
    this.img = null;
    this.drawAxis();
  }

  setPassband(lo, hi) {
    const p = this.passband;
    if (lo === null ? p === null : p && p[0] === lo && p[1] === hi) return;
    this.passband = lo === null ? null : [lo, hi];
    this.drawAxis();
  }

  // How far off frequency the station being received is, or null. From the first call on, the
  // band's edges are drawn into the rows as they come: they bend to a station off frequency, and
  // the bend scrolls away with it. The overlay's lines are left for the part not filled yet.
  setOffset(hz) {
    this.drawn = true;
    this.offset = hz;
    this.placeBand();
  }

  placeBand() {
    if (!this.span || !this.passband || !this.drawn) return;
    const [lo, hi] = this.passband, hz = this.offset || 0;
    $("wf-band").style.top = `${this.stamps.length / this.canvas.height * 100}%`;
    const live = $("wf-live");
    live.classList.toggle("on", this.offset !== null);
    live.style.left = `${(lo + hz) / this.span * 100}%`;
    live.style.width = `${(hi - lo) / this.span * 100}%`;
    if (this.offset !== null) {
      live.firstElementChild.textContent = `${hz > 0 ? "+" : hz < 0 ? "\u2212" : ""}${Math.abs(hz).toFixed(1)} Hz`;
      live.classList.toggle("inside", hi + hz > this.span * 0.85);
    }
  }

  // The band's edges in the row `d` of `n` bins.
  drawEdges(d, n) {
    if (!this.drawn || !this.passband) return;
    const colour = this.offset === null ? [90, 160, 255, 255] : [80, 230, 120, 255];
    for (const hz of this.passband) {
      const i = Math.round((hz + (this.offset || 0)) / this.span * n);
      if (i >= 0 && i < n) d.set(colour, i * 4);
    }
  }

  row(b) {
    if (b[0] !== this.rowType || !this.on) return;
    const n = b[2] | (b[3] << 8);
    const v = b.subarray(4, 4 + n);
    // b[1] is the noise level inside the radio's filter, worked out by the modem.
    const lo = b[1] - 6 / this.step, range = 50 / this.step;
    const c = this.canvas;
    const g = c.getContext("2d");
    if (c.width !== n) c.width = n;
    if (!this.img || this.img.width !== n) this.img = g.createImageData(n, 1);
    g.drawImage(c, 0, 0, n, c.height - 1, 0, 1, n, c.height - 1);
    const d = this.img.data;
    for (let i = 0; i < n; i++) {
      const k = Math.max(0, Math.min(255, Math.round((v[i] - lo) / range * 255))) * 3;
      d[i * 4] = PALETTE[k];
      d[i * 4 + 1] = PALETTE[k + 1];
      d[i * 4 + 2] = PALETTE[k + 2];
      d[i * 4 + 3] = 255;
    }
    this.drawEdges(d, n);
    if (this.ptt) {
      for (let i = 0; i < 4; i++) d.set([255, 40, 40, 255], i * 4);
    }
    g.putImageData(this.img, 0, 0);
    this.stamps.unshift(this.clock);
    if (this.stamps.length > c.height) this.stamps.length = c.height;
    this.placeBand();
  }

  mark(ts, loHz, hiHz, color) {
    const y = this.stamps.findIndex((s) => s <= ts);
    if (y < 0 || !this.on) return false;
    const c = this.canvas, g = c.getContext("2d");
    const x0 = Math.max(0, Math.round(loHz / this.span * c.width));
    const x1 = Math.min(c.width, Math.round(hiHz / this.span * c.width));
    g.fillStyle = color;
    g.fillRect(x0, y, Math.max(1, x1 - x0), 2);
    return true;
  }

  drawAxis() {
    if (!this.span) return;
    const c = $("wf-axis");
    const dpr = window.devicePixelRatio || 1;
    const w = c.clientWidth, h = c.clientHeight;
    c.width = Math.round(w * dpr);
    c.height = Math.round(h * dpr);
    const g = c.getContext("2d");
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    const css = getComputedStyle(document.documentElement);
    const band = $("wf-band");
    if (this.passband) {
      const [lo, hi] = this.passband;
      band.style.display = "block";
      band.style.left = `${lo / this.span * 100}%`;
      band.style.width = `${(hi - lo) / this.span * 100}%`;
      g.fillStyle = css.getPropertyValue("--band");
      g.globalAlpha = 0.35;
      g.fillRect(lo / this.span * w, 0, (hi - lo) / this.span * w, 4);
      g.globalAlpha = 1;
    } else {
      band.style.display = "none";
    }
    this.placeBand();
    const step = this.span > 4000 ? 1000 : 500;
    g.font = "11px system-ui, sans-serif";
    g.fillStyle = css.getPropertyValue("--dim");
    g.strokeStyle = css.getPropertyValue("--dim");
    g.textBaseline = "top";
    for (let f = 0; f <= this.span; f += step / 2) {
      const x = Math.round(f / this.span * (w - 1)) + 0.5;
      const major = f % step === 0;
      g.beginPath();
      g.moveTo(x, 0);
      g.lineTo(x, major ? 7 : 4);
      g.stroke();
      if (major) {
        g.textAlign = f === 0 ? "left" : f >= this.span ? "right" : "center";
        g.fillText(String(f), x, 9);
      }
    }
  }
}

class LogView {
  constructor(el, keep, show) {
    this.el = el;
    this.keep = keep;
    this.show = show;
    this.entries = [];
    this.offset = null;
    this.filter = () => true;
  }

  clear() {
    this.entries = [];
    this.render();
  }

  reset() {
    this.offset = null;
    this.clear();
  }

  setOffset(offset) {
    const first = this.offset === null;
    this.offset = offset;
    if (first) this.render();
  }

  clock(ts) {
    if (this.offset === null) return "";
    return new Date((ts + this.offset) * 1000).toLocaleTimeString([], { hour12: false });
  }

  row(e) {
    const li = document.createElement("li");
    li.className = e.cls;
    const t = document.createElement("time");
    t.textContent = this.clock(e.ts);
    const s = document.createElement("span");
    s.textContent = e.text;
    li.append(t, s);
    return li;
  }

  add(e) {
    this.entries.push(e);
    if (this.entries.length > this.keep) this.entries.splice(0, this.entries.length - this.keep);
    if (this.offset !== null && this.filter(e)) {
      const log = this.el;
      const stick = log.scrollTop + log.clientHeight >= log.scrollHeight - 4;
      log.appendChild(this.row(e));
      while (log.childElementCount > this.show) log.firstElementChild.remove();
      if (stick) log.scrollTop = log.scrollHeight;
    }
  }

  addOrCollapse(e) {
    const last = this.entries[this.entries.length - 1];
    if (!e.key || !last || last.key !== e.key) {
      this.add(e);
      return;
    }
    last.base ??= last.text;
    last.count = (last.count ?? 1) + 1;
    last.ts = e.ts;
    last.text = `${last.base}  ×${last.count}`;
    if (this.offset !== null && this.filter(last) && this.el.lastElementChild) {
      this.el.lastElementChild.replaceWith(this.row(last));
    }
  }

  render() {
    const log = this.el;
    log.replaceChildren();
    if (this.offset === null) return;
    const shown = this.entries.filter(this.filter).slice(-this.show);
    log.append(...shown.map((e) => this.row(e)));
    log.scrollTop = log.scrollHeight;
  }
}

function lineChart(c, points, now, span, lo, hi) {
  const dpr = window.devicePixelRatio || 1;
  const w = c.clientWidth, h = c.clientHeight;
  if (c.width !== Math.round(w * dpr) || c.height !== Math.round(h * dpr)) {
    c.width = Math.round(w * dpr);
    c.height = Math.round(h * dpr);
  }
  const g = c.getContext("2d");
  g.setTransform(dpr, 0, 0, dpr, 0, 0);
  g.clearRect(0, 0, w, h);
  const css = getComputedStyle(document.documentElement);
  const dim = css.getPropertyValue("--dim"), line = css.getPropertyValue("--line"), accent = css.getPropertyValue("--accent");
  lo = Math.min(lo, ...points.map((p) => Math.floor(p.v / 10) * 10));
  hi = Math.max(hi, ...points.map((p) => Math.ceil(p.v / 10) * 10));
  const left = 30, bottom = h - 4;
  const x = (ts) => left + (w - left - 4) * (1 - (now - ts) / span);
  const y = (v) => bottom - (bottom - 6) * (v - lo) / (hi - lo);
  g.font = "11px system-ui, sans-serif";
  g.textBaseline = "middle";
  for (let v = lo; v <= hi; v += 10) {
    g.strokeStyle = line;
    g.beginPath();
    g.moveTo(left, y(v));
    g.lineTo(w, y(v));
    g.stroke();
    g.fillStyle = dim;
    g.fillText(String(v), 2, y(v));
  }
  if (!points.length) return;
  g.strokeStyle = accent;
  g.fillStyle = accent;
  g.lineWidth = 1.5;
  g.beginPath();
  points.forEach((p, i) => (i ? g.lineTo(x(p.ts), y(p.v)) : g.moveTo(x(p.ts), y(p.v))));
  g.stroke();
  for (const p of points) {
    g.beginPath();
    g.arc(x(p.ts), y(p.v), 2.5, 0, 2 * Math.PI);
    g.fill();
  }
}
