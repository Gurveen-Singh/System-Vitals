# Security

System Vitals reads a great deal about the computer and can make a few changes to it. This document says what it
can do, what it refuses to do, and how that is enforced.

## What it can change
Only through `src-tauri/src/remediation/`, only in Guided mode (checked in the backend), and only after the owner
approves that specific action:

| Change | Scope | Undo |
|---|---|---|
| Move old temporary files to a holding folder | the signed-in user's temp folder; files created **and** modified 15+ days ago | restore |
| Delete held files for good | files of one recorded clean-up; a second approval naming the count | none (deliberately separate) |
| Move browser and package caches to a holding folder | cache folders of closed browsers and of npm, pip and Yarn | restore |
| Turn a startup program for all users off (administrator prompt) | one `HKLM` `StartupApproved` value of an existing all-users startup entry | turn back on (another prompt); earlier value restored exactly |
| Turn a startup program off | one per-user `StartupApproved` value (Task Manager's switch) | turn back on; earlier value restored exactly |

Everything else is read-only. The app also deletes its own old samples and log files (retention), and all of its
saved samples when the owner asks in Settings (a confirmation names the number; the backend refuses if it has
changed). It never deletes the user's files that way. Details and the safety matrix: docs/remediation.md.

## What it refuses to do
- Run shell commands, PowerShell or anything generated at run time. Fixes are typed handlers in Rust.
- Delete personal files, Docker volumes, WSL distributions or disks, databases or source code.
- Turn off Defender, the firewall or the page file.
- Act without approval, or in an unattended/automatic mode (none exists).
- Run with administrator rights. The app itself never does; see "Administrator actions" below.

## Administrator actions
The app never runs elevated. For an approved action that needs administrator rights it starts
`system-vitals-admin.exe` (next to the app) through the normal Windows prompt; nothing happens unless the prompt is
accepted, and each action has its own prompt. No service or scheduled task exists, and nothing stays elevated.
- The helper does only what is compiled into it: read start-up timing, or set or remove one machine-wide startup
  switch. It parses its arguments itself (names as hex, a fixed pipe-name pattern) and refuses anything else.
- A switch is written only for an existing all-users startup entry of that name, and only a value of up to 64
  bytes; no other key or value can be reached through it.
- Its answer goes back through a named pipe the app created; the app accepts it only from the helper's own process
  (client process ID), rejects remote clients, and reads at most 1 MB.
- A signed app refuses a helper not signed by the same publisher. Installed under Program Files, the helper can
  only be replaced by an administrator; a copy run from a user folder is flagged in the interface.
- The record of a change is written before the helper starts; after a crash, the registry decides.

## Trust boundaries
- **The page is less trusted than the backend.** It can only call the app's own commands and listen for its
  events (`src-tauri/capabilities/default.json`): no file system, shell, opener, HTTP or window plugins. Commands
  never accept file paths from the page: a clean-up names a preview ID the backend issued; a startup change names
  an item and the fingerprint the backend returned at review, and the backend reads the item again.
- **Content Security Policy:** scripts only from the app itself; no remote content (`tauri.conf.json`).
- **Untrusted text.** Event-log messages, registry values, file names, process command lines and Docker responses
  are data from other programs. They are displayed as text (React escapes them), never executed, never used to
  build commands, and never written to the log.
- **No network unless the owner uses the assistant's API or local option.** The app sends no telemetry. Its only
  other connection is to Docker's local named pipe, read-only. The assistant (docs/assistant-plan.md) connects, from
  the Rust backend only, to the one provider the owner chose (`api.anthropic.com`, `api.openai.com`, or Ollama on
  `127.0.0.1`), only when the owner sends a question. The page itself still cannot reach the network. (The WebView2
  runtime is part of Windows and updates itself outside the app.)

## Assistant
- It explains; it never acts. It has no tools and cannot call the app's commands; a fix it mentions must still be
  reviewed and approved on the app's own screens.
- It sees one prepared summary, shown in full first. Paths, the user's name and the computer's name are removed
  (`assistant::redact`, tested); program names can be left out. A question is accepted only about the summary
  the owner was shown (its ID), and only from the page's own text box.
- "Copy to your chat" sends nothing: the owner pastes the summary into their own chat app.
- API keys are stored in Windows Credential Manager for the signed-in user, never in settings, the log or the page;
  "Forget key" deletes them. Provider error messages are shortened and never echo the request.
- The log records provider, request size, duration and success only.

## Privacy
- Samples, settings and the change record stay on this computer (ARCHITECTURE.md, "Data on disk").
- The log holds counts, durations, states and command names only: no file paths, user or machine names, window
  titles or event text.

## Robustness
- The record of a change is written before the change; after a crash the disk or registry decides what happened.
- Moves use exclusive handles and refuse links, files that changed since review, and files outside the temp folder.
- COM is kept initialised for the process lifetime (`com.rs`) after a crash caused by unloading a shell library.
- Windows API out-parameters documented as required are always passed.

## Testing the safety rules
`src-tauri/src/remediation/tests.rs` and `remediation/startup_items/tests.rs` cover approval, mode, changed items,
links, permissions, interruption and undo, using throwaway folders and a throwaway registry key only. They never
touch the real temp folder or the real startup keys.

## Reporting a problem
This is a personal project without a security contact yet. Report issues privately to the repository owner rather
than in a public issue.

## Not yet done
No code signing (installers and programs show "unknown publisher" until the owner's certificate is configured;
see CONTRIBUTING.md), installer review, or external security review (Phase 7 in ROADMAP.md).
