# Proctal feature-completeness audit

Date: 2026-12-04. Read-only audit of `master` against `PLAN.md` (§1, §2, §5, §6, §8.3, §9, §10). Nothing was built, run or killed. "Done" means the call chain was read end to end in code (UI -> `ipc.ts` -> `build.rs`/capability -> `commands.rs` -> engine/platform) or covered by a test I found; it does not mean it was run on hardware.

**Verdict: feature-complete in code on Windows; not releasable.** Every spec feature has a UI, an IPC command and an engine path, and the earlier REVIEW blockers are fixed. Three things stop v1: the updater is absent, there is no Windows or macOS release signing/notarization pipeline, and the whole macOS side (platform crate, NSPanel overlay, activation policy, glass) has never been compiled or run. The M0.5 macOS proofs and the §10 acceptance measurements are not recorded anywhere.

## Counts

Done 27, Partial 7, Missing 4, Unverified 7 (total 45 rows; rows split by OS are counted by their first status).

## Cross-layer findings

- IPC: the 25 commands in `ui/src/ipc.ts` `COMMANDS` match `src-tauri/build.rs` `COMMANDS`, the `generate_handler!` list in `src-tauri/src/lib.rs:25-51`, and the isolation hook allow-list (`src-tauri/isolation/index.js`). Both capability files only list commands their window calls. No UI command lacks a Rust handler, and no Rust command lacks UI use.
- `UserAction`: all 13 variants are handled in `engine/actor/mod.rs:324-399`. `AddImage` has no JSON form on purpose and comes from `add_image` (`commands.rs:161`) and capture (`commands.rs:154`). The other variants are produced by the overlay, the practice controls, the tray or the hotkeys.
- `EngineEvent`: all 7 variants are produced by the engine and handled. `Clipboard` is intercepted in `hub.rs:96`; the others fold in `ui/src/state/engine.svelte.ts`. `Reconnecting` is emitted at `listen.rs:136`.
- Out-of-scope grep (`content_protect|contentProtected|sharingType|WDA_EXCLUDE|SetWindowDisplayAffinity`) over `crates`, `src-tauri/src`, `tauri.conf.json`, `ui/src`, `.github`: clean.
- `TODO|FIXME|unimplemented!|todo!`: zero hits in code. The only `VERIFY:` markers are in the macOS code (`shell.rs:230,242,275`, `glass.rs:49,57`, `macos/*.rs`) and in `ci.yml:139`.
- REVIEW.md items checked in code and now fixed:
  - F1 (`panic=abort` removed, `Cargo.toml:39`);
  - F2 (`shell.rs:103`);
  - F3 (`common/queue.rs` drop-guard);
  - F4 and F5 (`practice_mode.rs:27`, `Msg::Transcript{gen}`, tests `engine.rs:620-668`);
  - F6 (image paste/drop);
  - F7 (`mix`, `engine.rs:682`);
  - F8;
  - R10 (route stems);
  - S1;
  - S2 (isolation hook is a real allow-list);
  - the `.rtf` accept list;
  - the macOS stub (now implemented).
  - Not re-checked: F9-F12, R1-R9, D1-D12.

## Feature table

| Feature | Spec ref | Status | Evidence (file:line) | What's left |
|---|---|---|---|---|
| Practice loop: Asking -> Answering -> Scoring -> Feedback, timer, live captions of your answer | §1, §5.3 | Done | `engine/actor/practice_mode.rs:6-229`; `ui/src/main/pages/PracticePage.svelte`; `tests/engine.rs:450-605` | Question is text only (no TTS), yet the step text says "Listen to the question." (`PracticePage.svelte:~40`). Fix the copy or add speech. |
| Practice mix and count honoured | §1 | Done | `prompt/practice.rs:94-137`; `tests/engine.rs:682` | None. |
| Rubric, What worked, Improve, model answer UI | §5.3 | Done | `ui/src/practice/FeedbackView.svelte`; `prompt/practice.rs:90` | None. |
| Session review (History page, search, delete, clear, practice entries) | §1 | Done | `HistoryPage.svelte:64-104`; `commands.rs` list/delete/clear_history; `contracts.rs:514` | `list_history` reads the whole file per search keystroke (no limit). |
| Live captions: Windows loopback + mic | §1, §2 | Done (code); hardware not run here | `platform/windows/audio.rs`; `engine/actor/listen.rs`; decision log 2026-12-04 (Win overlay and audio verified by the developer) | None known. |
| Live captions: macOS tap + mic | §1, §2, §8.3 A2 | Unverified | `platform/macos/audio.rs`, `tap.rs:181-300` | Never compiled; needs a Mac. |
| Streamed Markdown with code and math, safe links | §1, §2, §6 | Done | `ui/src/markdown/*`; `markdown.test.ts` (fence, `$$`, table, list, setext, freeze, link tests) | None. |
| Résumé/JD context: import PDF/DOCX/TXT/MD, edit, delete | §1, §2 | Done | `ContextPage.svelte:51`; `commands.rs` `import_document`; `import/mod.rs` | The picker is an HTML file input, not the dialog plugin (§5 checklist). |
| Image paste/drop to attach | §1 | Done | `ui/src/design/imageInput.ts`; `ipc.ts addImage`; `commands.rs:161`; both capability files; isolation hook | The overlay is non-focusable, so Ctrl/Cmd+V may never reach it. Drop and the main window work. Needs a hands-on check. |
| Screen capture: Windows (xcap) | §1, §2 | Done | `windows/capture.rs`; `commands.rs:154`; hotkey path `hotkeys.rs` | Double JPEG encode (R1) is unchanged. |
| Screen capture: macOS (ScreenCaptureKit) | §1, §2 | Unverified | `macos/capture.rs:24-102` | Never compiled. Pointer-vs-display coordinate flip and BGRA order are marked VERIFY. |
| Overlay does not take focus: Windows | §2, §10 | Done | `shell.rs` win module (`WS_EX_NOACTIVATE`, `MA_NOACTIVATE`, `SW_SHOWNOACTIVATE`), `set_editor_focus` `shell.rs:176`; decision log 2026-12-04 | None. |
| Overlay does not take focus: macOS (tauri-nspanel) | §2, §5, §9 M0.5 | Unverified | `shell.rs:229-300` (3 VERIFY markers) | Never compiled. The objc2 fallback is documented but not built. |
| Overlay toolbar: listen + level, Answer/Stop, Capture, Ask, Practice, More, Hide | §5.1 | Done | `ui/src/overlay/Overlay.svelte:127-146` | None. |
| More tray: copy answer, clear transcript, remove images, answer from images, open main | §5.1 | Done | `Overlay.svelte:149-155` | None. |
| Ask editor with focus toggle | §2, §5.1 | Done (Windows) / Unverified (macOS) | `Overlay.svelte:93-110`; `shell.rs:176` | macOS `make_key_window` on a non-activating panel is marked VERIFY. |
| Caption rail (collapsible, partial/final, reconnecting state) | §5.1 | Done | `Overlay.svelte:~175-190`; `engine.svelte.ts` | None. |
| Answer surface (Markdown stream, follow, jump to latest, notice, aria-busy) | §5.1 | Done | `Overlay.svelte:~205-243` | None. |
| Main window: 8 sidebar entries all functional | §5.2 | Done | `App.svelte:25-50,120-157`; `pages/*`; `ConnectionPage.svelte` | None. |
| Connection: answer and separate transcription connection, test, key stored write-only | §2, §6 | Done | `ConnectionPage.svelte`; `commands.rs:76-100,119-135`; `providers/mod.rs` | None. |
| Onboarding with live permission checks | §5.4 | Partial | `OnboardingPage.svelte:16-80` | Permission status is read once and after a click on Allow. It is not re-polled, so a grant made in System Settings isn't shown until the page is reopened. macOS System audio always reports Unknown. Windows reports Granted for system audio and screen. "Finished" is a `localStorage` flag only. |
| Tray/menu-bar menu | §5.5 | Done (Windows) / Unverified (macOS) | `src-tauri/src/tray.rs:13-45` | Listen label is static. No macOS template icon. |
| Global shortcuts, at most 5, conflict-checked, no Option-only | §2, §5 | Done | `hotkeys.rs`; `ShortcutsPage.svelte:112`; `shortcuts.ts:35-53`; `commands.rs:59` | The Practice shortcut has no default (`contracts.rs:176`, `practice: None`). |
| Local history, save_history toggle | §1, §2 | Done | `store/history.rs`; `tests/engine.rs:210,527` | None. |
| Custom answer instructions, response structure, coding language, font size | §1, §5 | Done | `AnswersPage.svelte`; `prompt/instructions.rs`; `tests/engine.rs:340` | None. |
| Design tokens (ember/listening/critique, radii, spacing, glass recipe) | §5 | Done | `ui/src/design/tokens.css:5-12,90-94,123` | Light `--ember` is `#8a5116`, not the spec's `#B8732A`. This is a deliberate contrast choice (comment at `tokens.css:8`) and should be logged in the decision log. |
| Native-feel checklist | §5 | Partial | `design/base.css:24-74` (cursor, user-select, overscroll); drag regions in `App.svelte`/`Overlay.svelte` | No native context menus via the Tauri menu API (no `contextmenu` handling or `Menu` use in `ui/src`), so the default webview menu shows. File picking doesn't use the dialog plugin. |
| Reduce Transparency | §5 | Partial | `shell.rs:33-40` (set on page load); `state.rs:104`; `tokens.css:200-222`; both platform `Appearance` impls | Read once at page load. A system change while the app runs isn't picked up. |
| Reduced motion, forced-colors, prefers-contrast | §5, A4 | Done | `tokens.css:225,244,253`; `markdown.css:127` | None. |
| Copy rules (sentence case, what happened + how to fix) | §5 | Partial | `contracts.rs:329,331` | `PermissionDenied` prints the Rust Debug name ("SystemAudio access is off") and says "System Settings" on Windows. `SilentSystemAudio` is macOS-worded. The UI has a second copy set in `overlay/errors.ts`. REVIEW Q2 is unfixed. |
| §6 security list (CSP, headers, freezePrototype, isolation, navigation guard, new-window deny, links via `open_link`, per-window capabilities, endpoint allow-list, no redirects) | §6 | Done | `tauri.conf.json:36-52`; `security.rs`; `isolation/index.js`; `endpoint.rs:17-32`; `providers/mod.rs:82`; capabilities | No Rust unit tests for `security.rs` (REVIEW Q6). The isolation allow-list drifts if a command is added without editing both lists. |
| Out-of-scope rules | §1 | Done | grep clean | None. |
| Single instance, tray keeps app alive, main window re-openable | §2 | Done | `lib.rs:21`; `shell.rs:103` | None. |
| Liquid Glass M6 behind a flag | §2, §9 M6 | Done | `Cargo.toml` feature `liquid-glass`; `glass.rs` | It is on by default. The spec says "experiment behind a flag". macOS only, unverified. |
| Temml/MathML size experiment | §9 M6 | Missing | none | Optional. |
| Updater (`tauri-plugin-updater`, `requireSignedVersion`, signed endpoint) | §2, §8.3 A5, §9 M5 | Missing | `tauri.conf.json:90-97` holds `REPLACE_WITH_MINISIGN_PUBKEY` and `REPLACE-WITH-UPDATE-HOST`; `createUpdaterArtifacts:false` (`:69`); no updater crate, no `lib.rs` init, no UI. | Generate keys, add the plugin, add the capability, an update check and UI, publish a feed, flip `createUpdaterArtifacts`. |
| Windows installer signing (Artifact Signing) | §8.3 A5 | Missing | `tauri.conf.json:81-85` has `downloadBootstrapper` only, no `signCommand`; `ci.yml:139` stale VERIFY | Add `signCommand` and credentials. The installer is unsigned (SmartScreen warning). |
| macOS Developer ID signing + notarization + `.dmg` | §8.3 A5, §10 | Partial | `README.md:65-82` documents `APPLE_*`. `ci.yml:57-112` builds only an ad-hoc-signed arm64 `.app` and no `APPLE_*` env. | No release workflow, no dmg built in CI, no notarization run. TCC stability needs a Developer ID. |
| CI: Linux (core tests + clippy + Vitest + svelte-check), macOS build, Windows build | §8.3 A5 | Partial | `ci.yml:20-140` | The push trigger is `branches: [main]` but the branch is `master`, so only PRs run. No `cargo fmt`, no workspace clippy, no `cargo test -p proctal-platform`, no bindings-drift check, unpinned `@tauri-apps/cli@2`. The Windows job runs a full `tauri build` with the default `dmg/app/nsis` targets (no `--bundles nsis`); whether the CLI skips foreign targets is unconfirmed. |
| macOS platform: all trait methods (list_devices, open, SecretStore get/set, capture, Permissions status/request, Appearance) | §8.3 A2 | Unverified | `macos/{mod,audio,system,secrets,capture,tap,ffi}.rs`; no stubs remain; tap excludes own process (`tap.rs:217-225`); orphan cleanup (`tap.rs:181`); silence after 3 s (`audio.rs:24,133`) | Never compiled. Silence only fires if another process is audibly playing (a deliberate deviation from "3 s of exact zeros"). |
| macOS Info.plist and entitlements | §8.3 A5 | Done | `Info.plist` has `LSUIElement`, mic, audio-capture and screen-capture strings. `Entitlements.plist` has `device.audio-input`. `tauri.conf.json:72-77` has hardenedRuntime and `minimumSystemVersion` 14.2. | Signed run needed to confirm prompts. |
| macOS activation policy (Accessory <-> Regular) | §2, §8.3 A6 | Unverified | `shell.rs:103-118,283` | Never run. |
| M0.5 results recorded (NSPanel, process tap, idle GPU vibrancy vs solid, signed build prompts) | §9 M0.5 | Missing | Decision log has no macOS results. Windows items are logged. | Run on a Mac and log. |
| Footprint targets (mac <120 MB RAM, dmg <15 MB; Windows ~140 MB, NSIS <10 MB) | §2 | Unverified | no measurement in repo | Measure. |
| Acceptance: first answer token <2 s; captions for video and mic; practice yields feedback; overlay never takes focus | §10 | Unverified | Practice feedback is covered by fake-provider tests (`engine.rs:450`). The others need a live provider or hardware. | Manual run on both OSes. |
| Placeholder app icons | §8.3 A5 | Partial | `scripts/make-placeholder-icon.py`; `src-tauri/icons/` | Real icon and a macOS template tray icon. |

## §10 acceptance, one by one

| Criterion | Can it pass? | How verified |
|---|---|---|
| Onboarding checks pass | Windows: yes, but system audio and screen are hard-coded Granted. macOS: unverified. | Manual. The mic status comes from the registry on Windows and TCC on macOS (`macos/system.rs:21`). The live meter works only while "Check levels" runs. |
| Captions for a mock-interview video and for the mic | Windows: yes. macOS: unverified. | Manual with real provider credentials. |
| First answer token <2 s on the fast model | Probably (routing no longer sends behavioural questions to the deep model) | `examples/answer.rs` and Test connection report time to first token. No automated gate. |
| A practice session yields feedback | Yes in tests; live unverified | `tests/engine.rs:450` (fake providers). |
| Overlay never takes focus | Windows: yes (verified by the developer per the log). macOS: unverified. | Manual with the editor in focus. |
| Footprint targets | Unmeasured | Manual. |
| Out-of-scope grep clean | Yes | The grep above. No CI step runs it. Add one. |

## Blocking for v1

1. Wire the auto-updater: plugin, real minisign key and public key, feed URL, capability, UI trigger, `createUpdaterArtifacts`.
2. Release pipeline: Windows `signCommand`; macOS Developer ID signing and notarization in CI (`APPLE_*` secrets, `--bundles dmg`); remove the stale `ci.yml:139` note.
3. Compile macOS. The `mac-app` CI job and `cargo check --workspace` have never run, so expect API fixes (cidre 0.30.1, tauri-nspanel 2.1.1, `window-vibrancy` liquid glass).
4. Prove the macOS overlay, tap, permissions and activation policy on a Mac, and log the M0.5 results (decision log).
5. Fix the CI push trigger (`main` vs `master`).
6. Onboarding permission checks: re-poll status so grants made in the OS show up, and report real status for system audio.
7. Copy fixes: Debug enum names in `ProctalError::PermissionDenied`, OS-specific wording, the "Listen to the question" text with no TTS.

## Nice to have

- Native context menus through the Tauri menu API; dialog plugin for file import.
- Live Reduce Transparency updates.
- Default for the Practice shortcut; tray Listen label that reflects state; macOS template tray icon.
- Replace placeholder icons.
- CI hygiene: `cargo fmt`, workspace clippy, platform tests, bindings drift, pin the Tauri CLI, run the out-of-scope grep, add Windows `--bundles nsis`.
- Unit tests for `security.rs` and the hub cache.
- `list_history` limit and debounce.
- Temml experiment (M6). Decide whether Liquid Glass should default off.
- Log the light-theme `--ember` deviation. Remove stray `scratch_edit3.py` at the repo root and the `examples/win_*.rs` probes.
- Practice question audio (TTS) if "interviewer asks" should be spoken.

## Needs hardware/CI to verify

- All of `crates/proctal-platform/src/macos/**` and the `cfg(macos)` code in `src-tauri` (`shell.rs` mac module, `glass.rs`, `tauri_nspanel::init`).
- NSPanel non-activation on macOS 26 (and 27 beta) and typing in the Ask editor (`canBecomeKey` toggle).
- Process tap: levels, silence detection with denied permission, orphan cleanup, TCC prompts with a signed build.
- macOS permission pane URLs (`Privacy_AudioCapture`), ScreenCaptureKit pointer-display mapping and pixel order.
- Overlay idle GPU/energy with vibrancy and liquid glass vs solid. Footprint (RAM, dmg, NSIS sizes).
- Overlay paste (Ctrl/Cmd+V) behaviour on the non-focusable window. High-contrast rendering.
- Windows `tauri build` target filtering and NSIS output on CI. Live provider latency (<2 s first token).
- Updater end to end once it exists.
