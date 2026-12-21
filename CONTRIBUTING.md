# Contributing

## Setup (Windows 10/11)
1. Rust (stable, MSVC toolchain) and Visual Studio Build Tools with the C++ workload.
2. Node.js 24 and npm.
3. WebView2 runtime (included with current Windows).
4. `npm install`, then `npm run tauri dev`.

## Checks before a change is done
```
cd src-tauri
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test --lib            # also regenerates src/api/generated
cd ..
npx tsc --noEmit
npm run lint
npm test
npm run build
```
After changing sampling or anything the page polls, build a release (`npm run tauri build -- --no-bundle`), run
`scripts/benchmark.ps1 -Maximize` and record the result in docs/benchmarks.md.

## Installers
`npm run bundle` builds an NSIS installer and an MSI in `src-tauri/target/release/bundle/`. Both install for all
users into Program Files, which keeps the administrator helper where only administrators can replace it.
Installers are not signed yet. To sign, set `bundle.windows.certificateThumbprint` (a code-signing certificate in
the Windows certificate store) and `bundle.windows.timestampUrl` in `src-tauri/tauri.conf.json`, or a
`bundle.windows.signCommand`; once the app is signed, it refuses a helper that is not signed by the same publisher.

## Rules
CLAUDE.md lists the rules the code relies on; read it first. The most important:
- Never invent a reading. Unavailable data is `Unsupported` or `Unavailable`, and it never lowers the score.
- Rules decide from a sustained window, never from one sample, and are pure functions with tests.
- Only `remediation/` changes the system, only in Guided mode, only after approval of that specific action, and
  every change is recorded before it happens and can be undone.
- Tests that change things use throwaway folders and registry keys, never real ones.
- Logs contain counts, durations and states only.

## Common tasks
- **A new diagnostic rule:** add it beside its data (`engine.rs`, `process_rules.rs`, `startup.rs`, `health.rs`,
  `storage.rs` or `devenv.rs`) as a pure function, add tests with synthetic data, and document it in docs/rules.md.
  Add a setting only if the rule reads it.
- **A new value for the page:** add it to the Rust type, run `cargo test --lib export_bindings`, use it in the page;
  `tsc` shows every place that must handle it. Never edit `src/api/generated/`.
- **A new fix:** write a plan first (as docs/remediation-plan.md was), get the owner's approval, then implement it in
  `remediation/` with preview, approval, a record written before the change, undo, and safety tests. Add it to the
  table and safety matrix in docs/remediation.md and to SECURITY.md.
- **A new Windows API call:** keep it read-only unless it is in `remediation/`; pass every required out-parameter;
  call `com::keep_apartment_alive()` first if it uses COM or the shell.

## Commits
Small commits with a message that says what changed and why. The owner reviews and pushes.
