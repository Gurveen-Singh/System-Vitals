// JavaScript CPU profile of the page, summarised by script file and by function (localhost debugging port).
// Usage: node scripts/cdp-profile.mjs <seconds> [navigation button label]
const PORT = 9223;
const seconds = Number(process.argv[2] ?? 60);
const click = process.argv[3];

const targets = await (await fetch(`http://127.0.0.1:${PORT}/json`)).json();
const page = targets.find((t) => t.type === "page");
const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((ok, fail) => { ws.onopen = ok; ws.onerror = fail; });
let id = 0;
const waiting = new Map();
ws.onmessage = ({ data }) => { const m = JSON.parse(data); if (m.id) waiting.get(m.id)?.(m.result); };
const send = (method, params = {}) =>
  new Promise((resolve) => { waiting.set(++id, resolve); ws.send(JSON.stringify({ id, method, params })); });

if (click) {
  await send("Runtime.evaluate", { expression: `[...document.querySelectorAll("nav button")].find((b) => b.textContent === ${JSON.stringify(click)})?.click()` });
  await new Promise((r) => setTimeout(r, 10_000));
}
await send("Profiler.enable");
await send("Profiler.setSamplingInterval", { interval: 200 });
await send("Profiler.start");
await new Promise((r) => setTimeout(r, seconds * 1000));
const { profile } = await send("Profiler.stop");

// Self time per node from sample counts and time deltas.
const self = new Map();
profile.samples.forEach((nodeId, i) => self.set(nodeId, (self.get(nodeId) ?? 0) + (profile.timeDeltas[i] ?? 0)));
const byFile = new Map();
const byFunction = new Map();
for (const n of profile.nodes) {
  const us = self.get(n.id) ?? 0;
  const { url, functionName, lineNumber, columnNumber } = n.callFrame;
  if (["(idle)", "(program)", "(root)"].includes(functionName)) continue;
  const file = url ? url.split("/").pop().replace(/-[\w-]{8}\.js$/, ".js") : functionName || "(native)";
  byFile.set(file, (byFile.get(file) ?? 0) + us);
  const fn = `${file}:${functionName || "(anonymous)"}@${lineNumber}:${columnNumber}`;
  byFunction.set(fn, (byFunction.get(fn) ?? 0) + us);
}
const ms = (us) => +(us / 1000).toFixed(1);
const top = (m, n) => [...m].sort((a, b) => b[1] - a[1]).slice(0, n).map(([k, v]) => `${ms(v)} ms  ${k}`);
console.log(`JS self time over ${seconds} s: ${ms([...byFile.values()].reduce((a, b) => a + b, 0))} ms`);
console.log("By file:\n  " + top(byFile, 8).join("\n  "));
console.log("Top functions:\n  " + top(byFunction, 12).join("\n  "));
ws.close();
