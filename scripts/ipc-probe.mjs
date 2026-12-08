// Counts the page's IPC calls through the WebView2 debugging port (localhost only).
// Usage: node scripts/ipc-probe.mjs <seconds> [navigation button label]
const PORT = 9223;
const seconds = Number(process.argv[2] ?? 20);
const click = process.argv[3];

const targets = await (await fetch(`http://127.0.0.1:${PORT}/json`)).json();
const page = targets.find((t) => t.type === "page");
if (!page) throw new Error("No page target found");

const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((ok, fail) => { ws.onopen = ok; ws.onerror = fail; });

let id = 0;
const waiting = new Map();
const calls = {};
ws.onmessage = ({ data }) => {
  const msg = JSON.parse(data);
  if (msg.id) waiting.get(msg.id)?.(msg.result);
  if (msg.method === "Network.requestWillBeSent") {
    const url = new URL(msg.params.request.url);
    if (url.hostname === "ipc.localhost" && msg.params.request.method === "POST") {
      const name = url.pathname.slice(1);
      calls[name] = (calls[name] ?? 0) + 1;
    }
  }
};
const send = (method, params = {}) =>
  new Promise((resolve) => { waiting.set(++id, resolve); ws.send(JSON.stringify({ id, method, params })); });
const evaluate = async (expression) =>
  (await send("Runtime.evaluate", { expression, returnByValue: true })).result.value;

if (click) {
  await evaluate(
    `[...document.querySelectorAll("nav button")].find((b) => b.textContent === ${JSON.stringify(click)})?.click()`,
  );
}
await send("Network.enable");
await new Promise((r) => setTimeout(r, seconds * 1000));
console.log(JSON.stringify({
  seconds,
  visibility: await evaluate("document.visibilityState"),
  heading: await evaluate("document.querySelector('main h2')?.textContent"),
  calls,
}));
ws.close();
