# Plan: optional AI assistant

Status: **approved 2026-12-22 with the three recommendations, and built** (all three ways). The Anthropic and
OpenAI paths are tested with recorded request and response shapes only; no request was sent to either service
during development (no keys on this machine). Ollama was not installed, so the local path was tested only for its
"not running" message. Replies are not streamed yet.

## What it does
Explains the Diagnostic Center's findings in plain language and answers follow-up questions ("why is my laptop
slow after lunch?", "is it safe to turn off this program?"). It **never acts**: it cannot run fixes, change settings
or read anything itself. When a fix exists in the app it can only point to it; the owner still reviews and approves
it there. The deterministic rules stay the source of truth; the assistant explains them.

## Subscriptions are not API access
Claude Pro and ChatGPT Plus/Pro are subscriptions to the chat apps. They do **not** include API access, and other
apps cannot sign in with them. Using a model from inside System Vitals needs an API key from the provider's
developer platform (Anthropic Console, OpenAI Platform), billed per use, separately from the subscription. So the
plan offers three ways, and the first works with the subscriptions people already have:

| Way | Needs | What leaves the PC | Cost |
|---|---|---|---|
| **1. Copy to your chat** | Nothing; uses the owner's existing Claude or ChatGPT subscription | Nothing is sent by the app: it copies a prepared summary, the owner pastes it into claude.ai or chatgpt.com | Included in the subscription |
| **2. Your API key** | An API key (Anthropic or OpenAI to start) | The prepared summary and questions, sent by the app to that provider only | Per use; a typical explanation is a few thousand tokens (about $0.01-$0.05 on current flagship models) |
| **3. Local model** | Ollama (or similar) running on this PC | Nothing leaves the PC | Free; needs a capable PC |

**Choosing a model (ways 2 and 3):** the owner picks the provider, then a model from the list that provider's own
models endpoint returns (Anthropic `GET /v1/models`, OpenAI `GET /v1/models`, Ollama's local list), so new models
appear without an app update. Defaults: Claude Opus 5.5 for Anthropic; for OpenAI and local, the owner chooses.

## What the assistant sees
A prepared summary, the same for all three ways, shown in full before anything is copied or sent:
- the findings with their evidence, confidence and suggested fixes; the health score by category;
- a hardware summary (CPU model, memory, disk types, Windows version, power state);
- program names where a finding names them (for example "Chrome uses 2.1 GB").

Never included: file paths, user and machine names, window titles, command lines, event-log text, cache or file
lists. Program names can be switched off.

## Safety and privacy
- **Off by default**, and separate from Analyze Only / Guided: it changes nothing in either mode.
- **No network until used.** Today the app makes no internet connections. Ways 2 and 3 add outbound HTTPS from the
  Rust backend only, only to the chosen provider's fixed address (or `localhost` for way 3), only when the owner
  sends something. The page's security rules stay as they are (it still cannot reach the network itself).
- **API keys** are kept in Windows Credential Manager (encrypted for this Windows user), never in `settings.json`,
  the log or the page. "Forget key" removes it.
- **Untrusted output:** the reply is shown as text; any fix it mentions links to the app's own review screen,
  never to an action.
- The log records only that a request was sent, to which provider, its size and duration.

## Order of work
1. The prepared summary and its preview, plus way 1 (copy to chat): no network, no keys.
2. Way 2 with Anthropic, then OpenAI: provider and model choice, key storage, streaming replies, cost estimate.
3. Way 3 (local).

## Decisions for the owner
1. **Ways:** **recommendation: all three, in the order above** (copy-to-chat first, as it works with existing
   subscriptions at no extra cost).
2. **Data:** **recommendation: the summary as listed**, with program names included by default and switchable off,
   and the full preview shown before every send.
3. **First API providers:** **recommendation: Anthropic and OpenAI**; Google Gemini later if wanted.
