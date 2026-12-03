//! The page a live plot runs in. It holds no figure: Rust sends the figure, the streams and
//! the controls through the channel once the page is up.

use crate::figure::PLOTLY_JS;

/// The page, with `title` as its window title.
pub(crate) fn page(title: &str) -> String {
    let title = title
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>{title}</title>
<script src="{PLOTLY_JS}"></script>
<style>{STYLE}</style>
</head>
<body>
<div id="app"><form id="controls" autocomplete="off" onsubmit="return false"></form><div id="plot"></div></div>
<script>{SCRIPT}</script>
</body>
</html>
"#
    )
}

const STYLE: &str = r#"
html, body { margin: 0; height: 100%; background: #fff; color: #1f2328;
  font: 13px/1.4 system-ui, -apple-system, "Segoe UI", sans-serif; }
#app { display: flex; height: 100vh; }
#plot { flex: 1 1 auto; min-width: 0; height: 100vh; }
#controls { flex: 0 0 240px; box-sizing: border-box; height: 100vh; overflow-y: auto;
  padding: 16px 16px 8px; background: #f6f8fa; border-right: 1px solid #d0d7de; }
#controls:empty { display: none; }
.control { margin: 0 0 18px; }
.control .head { display: flex; justify-content: space-between; align-items: baseline;
  gap: 8px; margin-bottom: 6px; }
.control .name { font-weight: 600; }
.control output { font-variant-numeric: tabular-nums; color: #57606a; white-space: nowrap; }
.control input[type=range] { width: 100%; margin: 0; accent-color: #1f6feb; }
.control select { width: 100%; padding: 4px 6px; border: 1px solid #d0d7de;
  border-radius: 6px; background: #fff; font: inherit; }
.control.toggle label { display: flex; align-items: center; gap: 8px; cursor: pointer;
  font-weight: 600; }
.control.toggle input { width: 16px; height: 16px; margin: 0; accent-color: #1f6feb; }
.control button { width: 100%; padding: 6px 10px; border: 1px solid #d0d7de;
  border-radius: 6px; background: #fff; font: inherit; font-weight: 600; cursor: pointer; }
.control button:hover { background: #f3f4f6; }
.control button:active { background: #e6e8eb; }
"#;

/// The page runtime. Frames are queued as they arrive and applied once per animation
/// frame, so a page that falls behind applies several frames in one go instead of
/// redrawing for each. `window.__live` holds counters for tests.
const SCRIPT: &str = r#"
(function () {
  "use strict";
  const plot = document.getElementById("plot");
  const controlsEl = document.getElementById("controls");
  const live = window.__live = {
    figures: 0, frames: 0, applied: 0, resyncs: 0, overflows: 0, controlsSent: 0,
    draws: 0, lastDrawMs: 0, delayMs: 0,
  };
  const QUEUE_LIMIT = 64;
  let queue = [];
  let drawn = false;
  const streams = {};
  let scheduled = false;

  function schedule() {
    if (scheduled) return;
    scheduled = true;
    requestAnimationFrame(flush);
    setTimeout(flush, 100);
  }

  function resync(s) {
    if (s.waiting) return;
    s.waiting = true;
    live.resyncs++;
    htmlview.send({ op: "resync", name: s.spec.name }).catch(() => {});
  }

  htmlview.onMessage(m => { queue.push({ m }); trim(); schedule(); });
  htmlview.onArray((name, a) => {
    live.frames++;
    queue.push({ name, a: a.slice() });
    trim();
    schedule();
  });

  // A queue this long means the page cannot keep up: drop the frames and ask for
  // everything again, so memory stays bounded.
  function trim() {
    if (queue.length <= QUEUE_LIMIT) return;
    live.overflows++;
    const kept = queue.filter(q => q.m);
    const names = new Set(queue.filter(q => q.a).map(q => q.name));
    queue = kept;
    for (const name of names) if (streams[name]) { streams[name].waiting = false; resync(streams[name]); }
  }

  function traceIndex(target) {
    if (target.index !== undefined && target.index !== null) {
      return target.index < (plot.data || []).length ? target.index : -1;
    }
    const data = plot.data || [];
    for (let i = 0; i < data.length; i++) {
      if (data[i].meta && data[i].meta.live === target.tag) return i;
    }
    return -1;
  }

  function axisKey(id) { return (id || "x").replace(/^x/, "xaxis"); }

  function busyWait(ms) { const end = performance.now() + ms; while (performance.now() < end) {} }

  function flush() {
    if (!scheduled) return;
    scheduled = false;
    if (!window.Plotly) { schedule(); return; }
    const started = performance.now();
    if (live.delayMs) busyWait(live.delayMs);
    const items = queue;
    queue = [];
    let batch = new Map();
    let relayout = {};
    for (const item of items) {
      if (item.m) {
        draw(batch, relayout);
        batch = new Map();
        relayout = {};
        message(item.m);
      } else {
        frame(batch, relayout, item.name, item.a);
      }
    }
    draw(batch, relayout);
    live.lastDrawMs = performance.now() - started;
  }

  function message(m) {
    switch (m.op) {
      case "figure":
        Plotly.react(plot, m.figure.data, m.figure.layout, m.figure.config);
        drawn = true;
        live.figures++;
        for (const s of Object.values(streams)) { s.expected = null; s.waiting = false; }
        break;
      case "stream":
        streams[m.name] = { spec: m, expected: null, waiting: false };
        break;
      case "relayout":
        if (drawn) Plotly.relayout(plot, m.update);
        break;
      case "restyle":
        if (drawn) Plotly.restyle(plot, m.update, m.traces);
        break;
      case "controls":
        controls(m.controls);
        break;
      case "control_value":
        setControl(m.id, m.value);
        break;
      case "close":
        window.close();
        break;
    }
  }

  function num(v) { return Number.isNaN(v) ? null : v; }

  // Adds one frame of stream `name` to the batch for this draw.
  function frame(batch, relayout, name, a) {
    const s = streams[name];
    if (!s || !drawn) return;
    const spec = s.spec;
    const index = traceIndex(spec.target);
    if (index < 0) return;
    let b = batch.get(name);
    if (!b) { b = { index, spec, full: null, x: [], y: [], z: [] }; batch.set(name, b); }
    live.applied++;
    if (spec.kind === "replace_y") {
      b.full = { y: Array.from(a, num) };
      return;
    }
    if (spec.kind === "replace_xy") {
      const n = a.length / 2;
      b.full = { x: Array.from(a.subarray(0, n)), y: Array.from(a.subarray(n), num) };
      return;
    }
    const seq = a[0], replace = a[1] === 1, w = spec.width;
    const count = Math.floor((a.length - 2) / w);
    let skip = 0;
    if (replace) {
      s.waiting = false;
      b.full = { x: [], y: [], z: [] };
      b.x = b.full.x; b.y = b.full.y; b.z = b.full.z;
    } else {
      if (s.waiting) return;
      if (s.expected === null || seq > s.expected) { resync(s); return; }
      skip = s.expected - seq;
      if (skip >= count) return;
    }
    s.expected = seq + count;
    for (let i = skip; i < count; i++) {
      const o = 2 + i * w;
      if (spec.kind === "track") {
        b.x.push(a[o]); b.y.push(num(a[o + 1]));
      } else if (spec.kind === "wave") {
        b.x.push(a[o], a[o + 2]); b.y.push(num(a[o + 1]), num(a[o + 3]));
      } else if (spec.kind === "columns") {
        b.x.push(a[o]); b.z.push(Array.from(a.subarray(o + 1, o + w)));
      }
    }
    if (spec.follow && count > 0) {
      const last = a[2 + (count - 1) * w + (spec.kind === "wave" ? 2 : 0)];
      const trace = plot.data[index];
      const start = Math.max(0, last - spec.follow);
      relayout[axisKey(trace.xaxis) + ".range"] = [start, Math.max(start + spec.follow, last)];
    }
  }

  // Applies a batch with as few redraws as possible: replacements first, then one
  // extendTraces for line traces, one for heatmaps, then one relayout.
  function draw(batch, relayout) {
    if (!drawn) return;
    const lines = { x: [], y: [], idx: [], max: [] };
    const heat = { x: [], z: [], idx: [], max: [] };
    for (const b of batch.values()) {
      if (b.full) {
        const update = {};
        for (const k of Object.keys(b.full)) {
          if (b.spec.kind === "columns" ? k !== "y" : k !== "z") update[k] = [b.full[k]];
        }
        Plotly.restyle(plot, update, [b.index]);
        continue;
      }
      if (b.x.length === 0) continue;
      if (b.spec.kind === "columns") {
        heat.x.push(b.x); heat.z.push(b.z); heat.idx.push(b.index); heat.max.push(b.spec.max_points);
      } else {
        lines.x.push(b.x); lines.y.push(b.y); lines.idx.push(b.index); lines.max.push(b.spec.max_points);
      }
    }
    if (lines.idx.length) {
      Plotly.extendTraces(plot, { x: lines.x, y: lines.y }, lines.idx, { x: lines.max, y: lines.max });
    }
    if (heat.idx.length) {
      Plotly.extendTraces(plot, { x: heat.x, z: heat.z }, heat.idx, { x: heat.max, z: heat.max });
    }
    if (Object.keys(relayout).length) Plotly.relayout(plot, relayout);
    if (batch.size || Object.keys(relayout).length) live.draws++;
  }

  // Controls. Each sends its value when it changes, at most one message in flight per
  // control: a slider dragged quickly sends its newest value, not every step.
  const inflight = {}, waitingValue = {};
  function sendControl(id, value) {
    if (inflight[id]) { waitingValue[id] = { value }; return; }
    inflight[id] = true;
    live.controlsSent++;
    htmlview.send({ op: "control", id, value }).catch(() => {}).finally(() => {
      inflight[id] = false;
      const next = waitingValue[id];
      if (next) { delete waitingValue[id]; sendControl(id, next.value); }
    });
  }

  const setters = {};
  function decimals(step) {
    if (!step) return null;
    const s = String(step);
    return s.includes(".") ? s.split(".")[1].length : 0;
  }
  function format(v, c) {
    const d = decimals(c.step);
    let text;
    if (d !== null && !c.log) text = v.toFixed(d);
    else if (Math.abs(v) >= 100) text = v.toFixed(0);
    else if (Math.abs(v) >= 10) text = v.toFixed(1);
    else text = v.toFixed(2);
    return c.unit ? text + " " + c.unit : text;
  }

  function controls(list) {
    controlsEl.textContent = "";
    for (const c of list) {
      const box = document.createElement("div");
      box.className = "control " + c.kind;
      box.dataset.id = c.id;
      if (c.kind === "slider") {
        const head = document.createElement("div");
        head.className = "head";
        const name = document.createElement("label");
        name.className = "name";
        name.textContent = c.label;
        name.htmlFor = "control-" + c.id;
        const out = document.createElement("output");
        head.append(name, out);
        const input = document.createElement("input");
        input.type = "range";
        input.id = "control-" + c.id;
        input.name = c.id;
        const log = c.log;
        const toValue = p => log ? c.min * Math.pow(c.max / c.min, p / 1000) : Number(p);
        const toPos = v => log ? 1000 * Math.log(v / c.min) / Math.log(c.max / c.min) : v;
        if (log) { input.min = 0; input.max = 1000; input.step = 1; }
        else { input.min = c.min; input.max = c.max; input.step = c.step || "any"; }
        const show = v => { out.textContent = format(v, c); };
        setters[c.id] = v => { input.value = toPos(v); show(v); };
        setters[c.id](c.value);
        input.addEventListener("input", () => {
          const v = toValue(Number(input.value));
          show(v);
          sendControl(c.id, v);
        });
        box.append(head, input);
      } else if (c.kind === "toggle") {
        const label = document.createElement("label");
        const input = document.createElement("input");
        input.type = "checkbox";
        input.id = "control-" + c.id;
        input.name = c.id;
        input.checked = !!c.value;
        label.append(input, document.createTextNode(c.label));
        setters[c.id] = v => { input.checked = !!v; };
        input.addEventListener("change", () => sendControl(c.id, input.checked));
        box.append(label);
      } else if (c.kind === "select") {
        const head = document.createElement("div");
        head.className = "head";
        const name = document.createElement("label");
        name.className = "name";
        name.textContent = c.label;
        name.htmlFor = "control-" + c.id;
        head.append(name);
        const select = document.createElement("select");
        select.id = "control-" + c.id;
        select.name = c.id;
        c.options.forEach((o, i) => {
          const opt = document.createElement("option");
          opt.value = String(i);
          opt.textContent = o;
          select.append(opt);
        });
        select.value = String(c.value);
        setters[c.id] = v => { select.value = String(v); };
        select.addEventListener("change", () => sendControl(c.id, Number(select.value)));
        box.append(head, select);
      } else if (c.kind === "button") {
        const button = document.createElement("button");
        button.type = "button";
        button.id = "control-" + c.id;
        button.textContent = c.label;
        setters[c.id] = () => {};
        button.addEventListener("click", () => sendControl(c.id, null));
        box.append(button);
      }
      controlsEl.append(box);
    }
    if (drawn) Plotly.Plots.resize(plot);
  }

  function setControl(id, value) { if (setters[id]) setters[id](value); }

  window.addEventListener("resize", () => { if (drawn) Plotly.Plots.resize(plot); });
  htmlview.send({ op: "hello" }).catch(() => {});
})();
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_has_the_plot_element_and_escapes_the_title() {
        let html = page("<b>Live</b>");
        assert!(html.contains(r#"<div id="plot">"#));
        assert!(html.contains("<title>&lt;b&gt;Live&lt;/b&gt;</title>"));
        assert!(html.contains("htmlview.onArray"));
        assert_eq!(html.matches("</script>").count(), 2);
    }
}
