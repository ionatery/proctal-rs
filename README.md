# Proctal

Proctal is a lightweight desktop app for **practising job interviews**. An AI
interviewer asks questions grounded in your résumé and the job description, you
answer out loud, and Proctal scores the answer against a rubric, says what worked
and what to improve, and shows a model answer. Supporting tools: live captions of
the conversation, streamed Markdown answers with code highlighting and maths,
image questions, follow-up suggestions and a floating overlay that doesn't take
focus from your work.

Built with Rust, Tauri 2 and Svelte 5. Windows and macOS (14.2+) from one codebase.
Bring your own Azure OpenAI or OpenAI key; keys stay in the OS keychain and all
network calls are made from Rust.

Status: early development (v0.2.0). Windows is tested end to end; the macOS build
has not been verified on hardware yet ([scripts/mac-try.md](scripts/mac-try.md)).

## Keyboard shortcuts

Proctal works fully from the keyboard. Default global shortcuts (change them under
Settings → Shortcuts):

| Key | Action |
| --- | --- |
| F3 | Answer from the attached screenshots only, ignoring any spoken question (the "Answer from images" menu item) |
| F4 | Interact with the overlay on or off: it becomes clickable and the Ask box (or an open follow-up box) takes typing; Enter sends, Esc finishes. Otherwise clicks pass through the overlay and it never takes focus |
| F6 | Navigate the overlay: Tab / → next button, Shift+Tab / ← previous, Enter / Space press, ↑ ↓ PgUp PgDn Home End scroll the answer, Esc done |
| F7 | Adjust the overlay: arrows move, Shift+arrows resize, + / − opacity (see-through), [ / ] text size, Enter / Esc done |
| F8 | Show or hide the overlay |
| F9 | Start or stop listening |
| F10 | Answer: uses the latest spoken question together with any attached screenshots |
| F11 (Windows), F5 (macOS) | Capture the display the pointer is on and attach it (up to 6 screenshots). Proctal's own windows are left out, so the model sees what is underneath. macOS keeps F11 for Show Desktop |
| F12 | Start a practice session (macOS only; Windows reserves F12, so it is unbound there) |

Global shortcuts take the key from every other app while Proctal runs (for example F11
on Windows no longer toggles browser full screen). The navigate and adjust keys (Tab, Enter, arrows,
and so on) are taken only while those modes are on, and are released after 20 s (navigate)
or 10 s (adjust) without a key press. On laptops whose F-keys control brightness or
volume, hold Fn (or turn on Fn Lock on Windows, or "Use F1, F2, etc. keys as standard
function keys" on macOS).

## Repository layout

- `crates/proctal-core`: session engine, providers (Responses API, realtime
  transcription), prompts, practice scoring, stores and importers. No Tauri;
  tested on Linux CI.
- `crates/proctal-platform`: per-OS audio capture, keychain, screen capture and
  permissions (`windows/`, `macos/`, shared `common/`).
- `src-tauri/`: the Tauri shell (commands, windows and overlay, hotkeys, security),
  config, macOS `Info.plist` and entitlements, icons.
- `ui/`: the Svelte 5 + TypeScript + Vite frontend.
- `.github/workflows/`: `ci.yml` (tests and test builds on every push) and
  `release.yml` (draft release with Windows and macOS builds on a `v*` tag).

## Prerequisites

- Rust 1.97 or later (`rustup`), stable toolchain.
- Node.js 22 or later, with npm.
- macOS 14 or later for macOS builds. Xcode Command Line Tools are required.
- Windows 10 or 11. WebView2 is bootstrapped by the installer when needed.
- Linux is used only for core tests and UI checks. The Tauri app itself is not built on Linux in CI.

Install UI dependencies once:

```sh
npm ci --prefix ui
```

## Common commands

```sh
# Core tests (no WebKit or GTK needed)
cargo test -p proctal-core
cargo clippy -p proctal-core --all-targets -- -D warnings

# Frontend tests and type check
npm --prefix ui exec -- vitest run
npm --prefix ui run check

# Whole workspace compile check
cargo check --workspace

# Run the desktop app in development (starts Vite on http://localhost:1420)
npx --yes @tauri-apps/cli@2 dev

# Build installers
npx --yes @tauri-apps/cli@2 build
```

Output goes to `target/release/bundle/` (`dmg` and `macos/*.app` on macOS,
`nsis/*.exe` on Windows).

The icons are placeholders. To replace them, regenerate from a 1024×1024 PNG:

```sh
npx --yes @tauri-apps/cli@2 icon icon-source.png -o src-tauri/icons
```

## Code signing and notarization (macOS)

`tauri build` signs and notarizes only when these environment variables are set.
Without them it produces an unsigned build, which is fine for local development
but triggers Gatekeeper warnings and resets microphone and audio-capture
permissions on every build.

| Variable | Contents |
| --- | --- |
| `APPLE_CERTIFICATE` | Base64 of the exported Developer ID Application `.p12` |
| `APPLE_CERTIFICATE_PASSWORD` | Password for the `.p12` |
| `APPLE_SIGNING_IDENTITY` | For example `Developer ID Application: Name (TEAMID)` |
| `APPLE_ID` | Apple ID used for notarization |
| `APPLE_PASSWORD` | App-specific password for that Apple ID (not the account password) |
| `APPLE_TEAM_ID` | 10-character team ID |

In CI these are GitHub Actions secrets with the same names. The macOS job
signs only when `APPLE_SIGNING_IDENTITY` is set.

Hardened runtime is on and the app is not sandboxed. The entitlement
`com.apple.security.device.audio-input` is declared in `src-tauri/Entitlements.plist`.

## Code signing (Windows)

The NSIS installer is signed by the command in `bundle.windows.signCommand` in
`src-tauri/tauri.conf.json`. Tauri replaces `%1` with the path of each file to sign.
The current value is a placeholder (`REPLACE_WITH_ARTIFACT_SIGNING_COMMAND %1`).
Replace it with the Azure Artifact Signing (Trusted Signing) command, for example
a `signtool` invocation that uses the Artifact Signing dlib and metadata file, and
keep `%1` at the end. Until this is done, the Windows build fails by design.

VERIFY: confirm the exact Artifact Signing command line and whether `signCommand`
accepts a string or an object in the Tauri 2.12 schema.

## Updater signing (minisign)

TODO (Release): the updater is not wired yet. `tauri-plugin-updater` is not a dependency,
`createUpdaterArtifacts` is `false`, and the `plugins.updater` pubkey and endpoint are
placeholders. Nothing at runtime needs them. Before the first release: do the steps below, add
the plugin to `src-tauri/Cargo.toml` and `lib.rs`, and set `createUpdaterArtifacts` to `true`.

Auto-updates are signed with a minisign key. The updater requires signed versions
(`plugins.updater.requireSignedVersion: true`).

1. Generate a fresh key pair with a password. Never use an empty password.

   ```sh
   npx --yes @tauri-apps/cli@2 signer generate -w ~/.tauri/proctal.key
   ```

2. Put the printed public key into `plugins.updater.pubkey` in `src-tauri/tauri.conf.json`,
   replacing `REPLACE_WITH_MINISIGN_PUBKEY`.
3. Store the private key file contents as the CI secret `TAURI_SIGNING_PRIVATE_KEY`,
   and the password as `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`.
4. Set `plugins.updater.endpoints` to the real HTTPS update manifest URL
   (currently `REPLACE-WITH-UPDATE-HOST`).

Keep the private key out of the repository and back it up. Losing it means
existing installs cannot be updated.

VERIFY before the first release: the `requireSignedVersion` key name and location
in the tauri-plugin-updater 2.12 schema, and whether `tauri build` fails when
`createUpdaterArtifacts` is true and no private key is present.

## Notes

- The overlay is click-through and see-through by default: the mouse reaches the
  window underneath, and the overlay never takes keyboard focus from the app you are
  working in. Press F4 to click, drag, resize or type in it (paste images with
  Ctrl+V / Cmd+V there, or use Capture); press F4 or Esc again to go back. Navigate (F6) and adjust (F7) mode work without it. On macOS the
  overlay is a non-activating panel, so your app stays frontmost even while you type.
  On Windows typing needs the foreground, so focus mode takes it and hands it back to
  your app when the mode ends.
- Opacity (85% by default) makes the whole overlay see-through (glass and text
  together), so the windows behind it show.
- Network calls to AI providers happen only in Rust. The webview cannot reach them
  directly (see the Content Security Policy in `tauri.conf.json`).
