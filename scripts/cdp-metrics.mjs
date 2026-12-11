// Page main-thread work over a time window, via the WebView2 debugging port (localhost only).
// Usage: node scripts/cdp-metrics.mjs <seconds> [navigation button label]
const PORT = 9223;
const seconds = Number(process.argv[2] ?? 60);
const click = process.argv[3];

const targets = await (await fetch(`http://127.0.0.1:${PORT}/json`)).json();
const page = targets.find((t) => t.type === "page");
if (!page) throw new Error("No page target found");
const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((ok, fail) => { ws.onopen = ok; ws.onerror = fail; });

let id = 0;
const waiting = new Map();
ws.onmessage = ({ data }) => {
  const msg = JSON.parse(data);
  if (msg.id) waiting.get(msg.id)?.(msg.result);
};
const send = (method, params = {}) =>
  new Promise((resolve) => { waiting.set(++id, resolve); ws.send(JSON.stringify({ id, method, params })); });
const evaluate = async (expression) =>
  (await send("Runtime.evaluate", { expression, returnByValue: true })).result.value;
const metrics = async () =>
  Object.fromEntries((await send("Performance.getMetrics")).metrics.map((m) => [m.name, m.value]));

if (click) {
  await evaluate(`[...document.querySelectorAll("nav button")].find((b) => b.textContent === ${JSON.stringify(click)})?.click()`);
  await new Promise((r) => setTimeout(r, 10_000));
}
await send("Performance.enable");
const a = await metrics();
await new Promise((r) => setTimeout(r, seconds * 1000));
const b = await metrics();
const d = (k) => b[k] - a[k];
const perMinute = (k) => +((d(k) * 60) / seconds).toFixed(k.endsWith("Duration") ? 3 : 1);
console.log(JSON.stringify({
  page: await evaluate("document.querySelector('main h2')?.textContent"),
  // Seconds of main-thread time per minute.
  taskSecPerMin: perMinute("TaskDuration"),
  scriptSecPerMin: perMinute("ScriptDuration"),
  layoutSecPerMin: perMinute("LayoutDuration"),
  styleSecPerMin: perMinute("RecalcStyleDuration"),
  layoutsPerMin: perMinute("LayoutCount"),
  domElements: await evaluate("document.querySelectorAll('*').length"),
  chartPathChars: await evaluate("[...document.querySelectorAll('.recharts-line-curve')].reduce((n, p) => n + (p.getAttribute('d') ?? '').length, 0)"),
  jsHeapMB: +(b.JSHeapUsedSize / 1048576).toFixed(1),
}));
ws.close();
