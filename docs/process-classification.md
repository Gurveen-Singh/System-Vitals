# Process classification

Implemented in `src-tauri/src/classify.rs`. Rules are applied top to bottom; the first match wins, and the reason
is shown in Process Explorer.

| Order | Condition | Class |
|---|---|---|
| 1 | File does not match its signature | Potentially suspicious |
| 2 | Core Windows file name, outside the Windows folder, unsigned or untrusted | Potentially suspicious |
| 3 | PID 0/4, or a kernel process with no file | Essential Windows |
| 4 | No path: core Windows name (**by name only**) / anything else | Essential Windows / Unknown |
| 5 | Signature check still running | Unknown |
| 6 | Unsigned file in `Program Files\WindowsApps` (not a service or dev tool) | User or Background application |
| 7 | "Microsoft Windows" signature and (service, or in the Windows folder without a user window) | Essential Windows |
| 8 | Hosts a service: Microsoft / anyone else | Background application / Third-party service |
| 9 | Known development tool file name | Development tool |
| 10 | This program has a visible window | User application |
| 11 | Trusted signature / otherwise | Background application / Unknown |

An unfamiliar name or a missing signature is never, by itself, grounds for "suspicious". "Potentially suspicious"
is a prompt to check with security software, not a malware verdict.

The spec's "Potentially unnecessary" class is **not assigned**: deciding that needs usage history or user input.

## Signatures (`signature.rs`)
- Embedded Authenticode first, then the Windows security catalogs (SHA-256, then SHA-1).
- Offline: no revocation checking and no network retrieval, so "Trusted" does not rule out a revoked certificate.
- A single background thread verifies; results are cached per path, size and modification time.

## Limits without elevation
- Most processes of other accounts have unreadable paths. For service processes the configured service executable
  is used when its file name matches, and the UI labels it as such: it is not proof of what is actually running.
- Window detection only sees the current desktop session.
- Development tools are matched by file name.
