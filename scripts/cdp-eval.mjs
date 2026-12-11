// Evaluates one expression in the page via the localhost debugging port and prints the result.
// Usage: node scripts/cdp-eval.mjs "<expression>"
const targets = await (await fetch("http://127.0.0.1:9223/json")).json();
const ws = new WebSocket(targets.find((t) => t.type === "page").webSocketDebuggerUrl);
await new Promise((ok, fail) => { ws.onopen = ok; ws.onerror = fail; });
ws.send(JSON.stringify({ id: 1, method: "Runtime.evaluate", params: { expression: process.argv[2], returnByValue: true, awaitPromise: true } }));
const reply = await new Promise((resolve) => { ws.onmessage = ({ data }) => resolve(JSON.parse(data)); });
console.log(JSON.stringify(reply.result?.result?.value ?? reply.result?.exceptionDetails?.text ?? null));
ws.close();
