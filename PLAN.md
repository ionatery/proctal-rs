# Proctal on Rust + Tauri 2: build plan and agent architecture

Owner: Opus (decisions). This is the alternative to `C:\Projects\proctal-mac\PLAN.md` (native Swift). The product scope is the same, and the review fixes made to that plan carry over. Every agent reads only the sections its brief names. Agents may improve and de-duplicate within their own files without asking (section 8.1). Research basis: two research passes on 2026-12-04, sources in section 13. Versions are pinned where research confirmed them; "verify" marks the ones it didn't.

Reference behaviour: `C:\Projects\proctal` (C#/WPF), used for protocol and behaviour details only.

---

## 1. Product scope

Proctal is a **mock-interview practice app** for macOS first and Windows second, from one codebase.

- **Centre of the product:** practice sessions. An AI interviewer asks questions grounded in the user's résumé and job description, the user answers aloud, and Proctal gives a rubric score, what worked, what to improve, and a model answer. Session review follows.
- **Supporting features:**
  - live captions of system audio and the mic;
  - streamed Markdown answers with code and math;
  - résumé and JD context;
  - image attachments (paste or drop first; screen capture optional);
  - a floating overlay that doesn't steal focus;
  - ~~a menu-bar/tray icon~~ (removed, 2026-12-05 decision: Open/Quit live in the overlay More menu and the main window);
  - at most five global shortcuts;
  - local history;
  - custom answer instructions.
- **Out of scope; no agent implements, configures or researches these:**
  - window content protection or capture exclusion. Tauri's `set_content_protection` / `contentProtected`, `NSWindow.sharingType`, `WDA_EXCLUDEFROMCAPTURE` or any equivalent must never be called or set;
  - hiding from the Dock, the app switcher or the process list for concealment;
  - process-name masking;
  - any feature whose purpose is concealment during a real interview.

  The overlay is visible to screen capture. (Proctal is a regular Dock app on macOS, section 2; nothing is hidden from the user.)
- **v1 non-goals:** hosted backend and licensing (only the provider seam is built); Mac App Store; local speech models; Linux.

## 2. Stack decisions (final for v1)

| Layer | Choice | Why / evidence |
| --- | --- | --- |
| Shell | **Tauri 2** (latest 2.x, likely 2.12; pin exact). Not v3 alpha. | Small bundles (about 1–10 MB installers); one codebase |
| App style (mac) | ~~Menu-bar app (`LSUIElement`, Accessory policy)~~ Removed per the 2026-12-05 decision: a regular Dock app (no `LSUIElement`, no policy switching); a Dock click (`RunEvent::Reopen`) shows the main window; the overlay stays a non-activating panel. | tauri-nspanel's documented setup for reliable non-activating panels; the standard pattern for this app category |
| Overlay (mac) | **tauri-nspanel** v2.1.x (crates.io since September 2026): `nonactivating_panel` added with `add_style_mask`, never by replacing the mask. Floating level; collection behaviour `can_join_all_spaces \| full_screen_auxiliary \| ignores_cycle`; created once, hidden; shown and hidden on the main thread; `set_focus` never called. `canBecomeKey` is toggled true only while the small question editor is focused (Spotlight pattern). | Research risk #1: PR #139 reports activation leaks on macOS 27 betas because of the `object_setClass` conversion. Proven in M0.5. |
| Overlay (win) | `focusable(false)` (maps to `WS_EX_NOACTIVATE`), plus a subclass that returns `MA_NOACTIVATE` on `WM_MOUSEACTIVATE` and shows with `SW_SHOWNOACTIVATE`. The focusable flag is toggled around the question editor. | WebView2 clicks and `SW_SHOW` otherwise activate the window. Don't hand-set styles, because tao's style diff overwrites them. |
| Glass | Overlay: **window-vibrancy 0.8.x** `apply_vibrancy` (public NSVisualEffectView, `HudWindow`/`Popover` material) on mac, Mica/Acrylic on Windows. CSS glass on top: blur ≤ 20 px, saturate, a highlight border, at most 2–4 glass surfaces. Main window: **solid** system background, with vibrancy only in the sidebar. Real Liquid Glass (`tauri-plugin-liquid-glass` 0.1.x or window-vibrancy's macOS 26 API) is an **M6 experiment behind a feature flag**, because it uses private APIs and is pre-1.0. | Reported: `transparent: true` on macOS forces continuous recomposite, at about 8× GPU power. M0.5 measures idle power on the overlay. If it's bad, the overlay becomes solid with vibrancy only when visible. |
| Frontend | **Svelte 5 + TypeScript + Vite** SPA (no SvelteKit) | About 2–5 KB of runtime, signal-based updates, simple forms; the closest mental model for a C#/XAML developer |
| Typed IPC | **ts-rs** generates TS types from Rust structs; command wrappers are hand-written in `ui/src/ipc.ts` | tauri-specta is still a release candidate (rc.29) and depends on an unreleased Tauri fix; ts-rs is stable |
| Streaming to UI | Tauri **`Channel<T>`** per stream (answer deltas, captions, levels), never global events. Levels are throttled to 20 Hz; answer deltas are coalesced every 30 ms in Rust. | Tauri docs: events evaluate JS, are JSON-only, and aren't built for throughput. Channels are ordered and scoped to the caller. |
| Markdown | **In the UI**, with our own block splitter (`ui/src/markdown/`): closed blocks are frozen and rendered once; only the open tail is re-rendered, after a remend-style fixup (closing open fences, `$$` and table rows). Renderer: **markdown-it** with `html:false` and a link validator. | Re-parsing the whole text each token is O(n²). Freezing only *closed* blocks is the rule from the Swift-plan review. markdown-it is mature and supports sanitising plugins. streaming-markdown was considered but is WIP and its upstream is unmaintained. |
| Code highlight | **Shiki 4.x** `shiki/core` + the JavaScript regex engine (`forgiving: true`), with grammars for python, js/ts, java, cpp, c, go, sql, bash, json only | No 466 KB WASM; about 20 KB of engine plus the grammars |
| Math | **KaTeX** (about 277 KB JS, 24 KB CSS, fonts bundled locally) | Synchronous and fast. WebKit MathML is still converging and macOS 14 ships an older engine, so Temml is a later size experiment. |
| Rust async | tokio | Standard |
| Realtime WS | **tokio-tungstenite 0.30** + rustls, with the crypto provider installed explicitly at startup | Avoids the known rustls 0.23 provider panic. Custom headers via `Request`. |
| LLM streaming | **reqwest** + a **hand-written SSE parser** (about 80 lines, fully tested) | reqwest-eventsource and eventsource-stream have been stale since 2024. async-openai is skipped to keep dependencies small; the Responses and realtime GA wire structs are written with serde. |
| Providers | Azure OpenAI and OpenAI API, behind `AnswerProvider` / `TranscriptionProvider` traits | The realtime GA schema only (the beta schema was removed 2026-05-12) |
| Mac system audio | **cidre** (Core Audio process tap: `CATapDescription`, `AudioHardwareCreateProcessTap`, a private aggregate device, an IO proc) | Hyprnote's `crates/audio/src/speaker/macos.rs` is a working reference. Unsafe bridging is isolated in one file. |
| Mic | **cpal** 0.18.x (pin) | Standard |
| Windows loopback | **wasapi** crate (HEnquist), with loopback on the render device | Finer control than cpal, whose loopback behaviour is being reworked (PR #1441) |
| Resampling | **rubato 2.0** (`Fft` for a fixed 48→24 kHz ratio) | Current API (audioadapter) |
| Speech gating | Local RMS/VAD gate: 300 ms pre-roll, 500 ms hangover. Commit after a pause or 25 s. | Cuts billable silence; the pre-roll preserves soft word beginnings |
| Secrets | **keyring-core 1.x** + `apple-native-keyring-store` / `windows-native-keyring-store` (pin). Fallback: keyring 3.6.3. | The ecosystem's current direction |
| Hotkeys | **tauri-plugin-global-shortcut**, at most 5 shortcuts (show/hide, listen, answer, capture, practice). Everything else is local to the overlay. | Uses Carbon `RegisterEventHotKey` on mac, so no Accessibility permission. Option-only combos are broken on macOS 15, so use ⌃⌥ or ⌘⇧ combos. |
| Images | Paste and drop first. Optional capture: **ScreenCaptureKit** via `screencapturekit-rs` on mac (with `CGPreflightScreenCaptureAccess` checked first) and **xcap** on Windows. Images become JPEG q0.8, at most 2048 px, with thumbnails in the UI. | xcap's mac path uses a deprecated API and silently returns desktop-only images without permission |
| Documents | **pdf-extract** (evaluate pdf_oxide 0.3 in M0.5); DOCX via **zip + quick-xml** reading `word/document.xml`; .txt/.md directly. Extracted text is always user-editable. | pdfium adds 10–20 MB, which breaks the footprint target |
| Storage | JSON in the Tauri `app_data_dir` (atomic temp-file + rename), history as JSON Lines (append-only), files `0600` | No full rewrites while streaming |
| Logging | `tracing` + `tracing-appender` (daily rotate, 7 files), with a `Redacted<T>` wrapper for transcript, résumé, prompt and answer text | Field-debuggable without leaking PII |
| Single instance | tauri-plugin-single-instance | |
| Updates | **tauri-plugin-updater ≥ 2.12** with `requireSignedVersion: true`, minisign keys generated fresh (never with an empty password) | The updater's signing requirement is mandatory |

**Footprint targets (honest for a webview app):**
- macOS: idle RAM under 120 MB including the WebKit processes; `.dmg` under 15 MB.
- Windows: idle RAM about 140 MB (WebView2 shares Edge's runtime); NSIS installer under 10 MB with `downloadBootstrapper`.
- Near-zero idle CPU: no timers while not listening, and the overlay is hidden rather than destroyed.

## 3. Architecture

```
                 ┌──────────────────────── ui/ (Svelte 5, WebKit / WebView2) ───────────────────────┐
                 │  Overlay view · Main window views · markdown/ (splitter + markdown-it + Shiki    │
                 │  + KaTeX) · design tokens (CSS) · ipc.ts (typed wrappers, ts-rs types)           │
                 └──────────── invoke(cmd) ▲ Channel<AnswerChunk|CaptionEvent|Levels|Phase> ────────┘
                                           │
  src-tauri/ (thin adapter) ───────────────┴───────────────────────────────────────────────────────
     commands.rs  → forwards to Engine;  windows.rs (overlay panel, main window, activation policy)
     hotkeys.rs, security.rs (on_navigation allow-list, new-window deny, link opener)
                                           │ Engine API (async, Send)
  crates/proctal-core (pure Rust, NO tauri, compiles and tests on Linux CI) ───────────────────────
     engine/  session state machine actor: Idle → Connecting → Listening → Answering;
              Practice(Asking → Answering → Scoring → Feedback); one CancellationToken tree
     providers/ azure.rs, openai.rs (Responses SSE, realtime transcription WS, reconnect/rotation)
     transcript/ buffer, question assembler, VAD gate     prompt/ builder, retriever, presets, rubric
     store/ prefs, documents, history(jsonl)              import/ pdf, docx, text
     sse.rs, endpoint.rs (host allow-list, no redirects carrying credentials)
                                           │ traits only
  crates/proctal-platform (cfg-gated per OS) ──────────────────────────────────────────────────────
     audio::{SystemAudio, Mic} → Stream<AudioFrame>   macos/ (cidre tap, cpal)  windows/ (wasapi, cpal)
     secrets::SecretStore   capture::ScreenCapture   permissions::{status, request}
```

Rules:
- **The state machine lives in `proctal-core`, not in the Tauri layer.** It is driven entirely through traits, so the whole session logic, including practice scoring, is unit-tested on Linux CI with fake audio and fake providers. This improves on the Swift plan, where the state machine lived in the app layer.
- **`src-tauri` holds no business logic.** Commands are one-line forwards.
- **The UI holds no business logic.** It renders state and sends `UserAction`s.

## 4. Frozen contracts (Opus writes these before M0.5)

Location: `crates/proctal-core/src/contracts.rs` and `crates/proctal-platform/src/lib.rs`. Changes only via Opus.

```rust
// ---- models (serde + ts-rs export) ----
pub enum Speaker { Interviewer, Candidate }
pub struct AudioFrame { pub speaker: Speaker, pub pcm16: bytes::Bytes /*24 kHz mono, 100 ms*/, pub rms: f32 }
pub struct CaptionTurn { id: u64, speaker: Speaker, text: String, is_final: bool, started_at_ms: i64 }
pub struct ContextDocument { id: Uuid, title: String, kind: DocKind /*Resume|JobDescription|Notes*/, text: String, imported_at: i64 }
pub struct Attachment { id: Uuid, jpeg: Bytes, width: u32, height: u32 }          // never serialised to the UI; UI gets thumbnails
pub struct AppPreferences { schema_version: u32, provider: ProviderKind, endpoint: String, answer_model: String,
    transcribe_model: String, reasoning: Reasoning, response_structure: ResponseStructure, custom_instructions: String,
    coding_language: String, mic_enabled: bool, output_device: Option<String>, input_device: Option<String>,
    answer_font_px: u8, save_history: bool, auto_answer: bool, hotkeys: HotkeyMap }  // #[serde(default)] on every field
pub enum SessionPhase { Idle, Connecting, Listening, Answering, Practice(PracticeStep) }
pub enum UserAction { ToggleListening, Answer{typed: Option<String>}, AnswerImages, Cancel, AddImage(Bytes),
    StartPractice, SubmitPracticeAnswer, NextQuestion, CopyAnswer, ... }
pub enum ProctalError { NotConfigured, PermissionDenied(Permission), SilentSystemAudio, Network(String),
    Provider{status: u16, message: String}, Cancelled }   // Display = what happened + how to fix

// ---- platform traits (proctal-platform) ----
#[async_trait] pub trait AudioSourceFactory: Send + Sync {
    async fn open(&self, speaker: Speaker, device: Option<String>) -> Result<BoxStream<'static, AudioFrame>, ProctalError>; }
pub trait SecretStore: Send + Sync { fn get(&self, account: &str) -> Result<Option<String>>; fn set(&self, account: &str, v: Option<&str>) -> Result<()>; }
#[async_trait] pub trait ScreenCapture: Send + Sync { async fn capture_display_under_pointer(&self) -> Result<Attachment>; }
pub trait Permissions: Send + Sync { fn status(&self, p: Permission) -> PermissionStatus; fn request(&self, p: Permission); }

// ---- provider traits (proctal-core) ----
pub trait AnswerProvider: Send + Sync {
    fn stream(&self, req: AnswerRequest, cancel: CancellationToken) -> BoxStream<'static, Result<AnswerEvent>>; } // Delta|Done{usage,tier}
pub trait TranscriptionProvider: Send + Sync {
    fn run(&self, speaker: Speaker, hints: Vec<String>, audio: BoxStream<'static, AudioFrame>, cancel: CancellationToken)
        -> BoxStream<'static, TranscriptionEvent>; }  // Partial|Final|Reconnecting|Error; owns reconnect + session rotation + final flush

// ---- engine (proctal-core) ----
pub struct Engine; impl Engine {
    pub fn new(deps: EngineDeps) -> (Self, EngineOutputs);  // outputs: phase, captions, answer chunks, levels, errors (tokio watch/mpsc)
    pub fn perform(&self, action: UserAction); }
```

## 5. Design system (A4 implements; the Rust side respects it)

**Direction.** A quiet practice room. Glass only where content floats over the user's work (the overlay and toolbars). The main window looks like a standard Mac window with a sidebar. The one bold element is the answer surface: large, calm type, with one warm accent that marks "live" and "your turn".

**Tokens (CSS custom properties, `ui/src/design/tokens.css`):**

| Token | Value |
| --- | --- |
| `--ember` | `#E8A85C` dark / `#B8732A` light, for live state and primary overlay action |
| `--listening` | `#7CC79A`, for the level dot only |
| `--critique` | `#E07A6E`, for "Improve" items only |
| Text | `color-scheme: light dark`; `CanvasText` and system-like greys tuned per scheme. Contrast ≥ 4.5:1 on glass, verified. |
| Type | `-apple-system, system-ui, "Segoe UI Variable", sans-serif`; code in `ui-monospace, "SF Mono", "Cascadia Code", monospace`. Answer 17 px (13–24 adjustable), line-height 1.45. |
| Radii | Panel 22, group 14, control 8, pills for overlay buttons |
| Spacing | 4 / 8 / 12 / 16 / 24 / 32 |
| Glass recipe | `background: color-mix(in srgb, Canvas 55%, transparent)`, `-webkit-backdrop-filter` + `backdrop-filter: blur(18px) saturate(160%)`, a 1 px inner highlight `rgba(255,255,255,.18)`, with a solid-card default and glass layered under `@supports`. No SVG refraction (WebKit bug 245510). |
| Motion | Three moments only: the toolbar morphing into the More menu; the level-dot pulse; feedback items revealing after scoring. All are off under `prefers-reduced-motion`. |

**Native-feel checklist.** These are the web-app tells to remove:
- `cursor: default` on chrome;
- `user-select: none` on chrome but not on answer text;
- `:focus-visible` rings only;
- `overscroll-behavior: none` outside scroll regions;
- `data-tauri-drag-region` title areas;
- no web-style hover lifts;
- native context menus via the Tauri menu API;
- system dialogs via the dialog plugin.

**Reduce Transparency.** WebKit doesn't support `prefers-reduced-transparency`. Rust reads `NSWorkspace.accessibilityDisplayShouldReduceTransparency` (Windows: the transparency-effects setting) and sets `data-reduce-transparency` on `<html>`, which makes everything solid.

**Surfaces:**
1. **Overlay.** Toolbar (listen + level, Answer, Capture, Ask, Practice, More, Hide), a collapsible caption rail, and the answer surface.
2. **Main window.** Sidebar entries: Home, Context, Practice, Answers, Audio, Connection, Shortcuts, History.
3. **Practice session.** Question, a "your turn" ring with a timer, live captions of your answer, then feedback (rubric scores, What worked, Improve, model answer).
4. **Onboarding.** Connect; add context; permissions with live checks (the mic level moves, the system tap isn't silent).
5. ~~Tray/menu-bar menu.~~ Removed per the 2026-12-05 decision; its actions are in the overlay More menu (Open Proctal, Quit Proctal) and the main window sidebar (Quit Proctal).

**Copy.** Sentence case. Actions are named by what they do. Errors say what happened and how to fix it.

## 6. Security (A7 reviews every item)

The answer pane renders **untrusted LLM text**, and Cluely's 2025 RCE came from exactly that combination: a missing navigation guard plus links rendered as Markdown. Required:

- **CSP set.** The default is `null`.
  ```
  default-src 'self'
  script-src 'self'
  style-src 'self' 'unsafe-inline'   (Svelte, KaTeX)
  img-src 'self' data: blob:
  font-src 'self'
  connect-src ipc: http://ipc.localhost
  ```
  No CDN. Never set `dangerousDisableAssetCspModification`.
- **Network from Rust only.** All network calls happen in Rust. The webview cannot reach provider hosts.
- **Hardening config.** `freezePrototype: true`, `withGlobalTauri: false`, and `app.security.headers` set.
- **Navigation.** An `on_navigation` handler allows only the app origin (plus the dev URL in debug builds). The new-window handler denies everything.
- **Markdown safety.** `html:false`. The link validator allows only `https:` and `mailto:`. Links render as buttons that call a Rust `open_link` command, which re-validates and opens through the opener plugin after a confirmation. Images in answers aren't loaded.
- **Capabilities per window.** Overlay and main get separate capability files listing only their commands, declared in `build.rs` with `AppManifest::commands`. The opener is trimmed below its defaults.
- **Isolation pattern** enabled if it works with the Vite build in M0.5; the decision is recorded in the decision log.
- **No test or E2E plugins in release builds.** They are behind `#[cfg(debug_assertions)]` and a Cargo feature.
- **Endpoint allow-list.** Only `*.openai.azure.com`, `*.services.ai.azure.com` and `api.openai.com`. Redirects are disabled on clients that carry credentials. Keys are never sent to the UI.

## 7. Repository layout and ownership

```
proctal-rs/
  PLAN.md, Cargo.toml (workspace)                               Opus
  crates/proctal-core/src/contracts.rs                          Opus (frozen)
  crates/proctal-core/** (rest) + tests/                        A1
  crates/proctal-platform/src/lib.rs                            Opus (frozen traits)
  crates/proctal-platform/src/macos/**                          A2
  crates/proctal-platform/src/windows/**                        A3
  src-tauri/src/**, Cargo.toml, build.rs, capabilities/        A6
  src-tauri/tauri.conf.json, Info.plist, Entitlements.plist,
    icons/                                                      A5
  ui/** (Svelte app, design/, markdown/, ipc.ts, mocks/)        A4
  .github/workflows/**, scripts/**, README.md                   A5
  REVIEW.md                                                     A7
```

## 8. Agent roster

| ID | Model | Role | Phase |
| --- | --- | --- | --- |
| O | Opus | Contracts, briefs, decisions, gates, final verdict | all |
| A1 | Sonnet | Core: engine state machine, providers (SSE, realtime WS, reconnect, rotation), transcript and VAD gate, prompt and rubric, stores, importers. Heavy unit tests with fakes. | 1 |
| A2 | Sonnet | macOS platform: cidre process tap with silence detection, cpal mic, keyring store, ScreenCaptureKit capture, permissions, reduce-transparency read | 0.5, 1 |
| A3 | Sonnet | Windows platform: wasapi loopback, cpal mic, keyring store, xcap capture, permissions | 1 |
| A4 | Sonnet | UI: design tokens, all views, the streaming Markdown splitter and renderer (Vitest), mock IPC | 1 |
| A5 | Haiku | Config and packaging: tauri.conf, capabilities, plist/entitlements, CI, signing/notarization/updater config, README | 0.5, 1 |
| A6 | Sonnet | Integrator: src-tauri commands, channels, overlay panel / no-activate window, activation-policy switching, tray, hotkeys, security handlers | 0.5, 2 |
| A7 | Sonnet (fresh) | Reviewer: compile-risk, cross-crate API consistency, concurrency and cancellation, the section 6 security list, the section 1 out-of-scope grep, the accessibility floor. Writes REVIEW.md. | 3 |
| A8 | Haiku | Mechanical fixes from REVIEW.md and compiler output | 3–4 |
| A9 | Sonnet | Logic fixes from REVIEW.md and runtime bugs | 3–4 |

### 8.1 Standing licence to improve

Agents remove redundancy, simplify, and choose better crates, APIs or algorithms within their own files without asking. Anything that touches another owner's files, a frozen contract, the section 1 out-of-scope rules, the section 6 security list, the footprint targets, or a user-visible capability is **proposed** in the report, not done. Every improvement is listed with a one-line reason, and Opus logs the accepted ones.

### 8.2 Brief template

```
Goal: <one sentence>
You own: <paths>. Edit nothing else; list needed changes in your report.
Read first: PLAN.md §<n>; contracts.rs; platform lib.rs; reference files: <explicit list>.
Constraints: Rust stable (edition 2021), versions pinned per PLAN §2, no new crates without a reason in your
  report, no content protection / capture exclusion of any kind, tracing with Redacted<T> for user text,
  no unwrap() outside tests, every long-running task takes a CancellationToken.
Improve freely within your files (PLAN §8.1).
You may not be able to compile here: write explicit types, avoid speculative APIs, mark any API you are unsure of with
  `// VERIFY:` so A7 and the compiler loop can find it.
Done when: <checklist>
Return ≤300 words: files written, improvements made (why), contract deviations, VERIFY list, open risks.
```

### 8.3 Done-when checklists

- **A1.**
  - Engine transitions are covered by tests driven by fake `AudioSourceFactory` and fake providers, including cancellation mid-answer and a mid-session transcription reconnect.
  - The SSE parser and realtime event decoding are tested against captured payloads.
  - The VAD gate is tested for pre-roll and hangover.
  - At least one test is ported from each relevant reference test file (`TranscriptionLifecycleTests`, `ConversationContextTests`, `ResponseInstructionTests`, `FastModeTests`).
  - `cargo test -p proctal-core` passes on Linux.
- **A2.**
  - The tap captures all processes except our own, converted to 24 kHz frames.
  - `SilentSystemAudio` fires after 3 s of exact zeros.
  - Orphaned taps are cleaned up on start.
  - Permission status works for mic, system audio and screen recording (system audio has no preflight API, so status is "unknown until first capture" and the silence check covers it).
- **A3.**
  - Loopback works on the selected render device, and the mic works.
  - Device-loss surfaces an error rather than hanging.
  - Frames match the trait contract.
- **A4.**
  - Every surface in section 5 renders against `mocks/`.
  - The Markdown splitter has Vitest cases: unterminated fence, table mid-row, `$$` open, list continuation, and the setext-heading retro-change.
  - Frozen blocks never re-render (checked with a render-count test).
  - Links render as safe buttons.
  - Reduce motion and reduce transparency are respected.
- **A5.**
  - The `tauri build` config produces a signed and notarized `.dmg` when the `APPLE_*` secrets are present, and an NSIS installer with `downloadBootstrapper` and `signCommand` for Artifact Signing (with `%1`).
  - The updater uses `requireSignedVersion`.
  - CI runs: Linux (core tests + Vitest), macOS (build), Windows (build).
  - Info.plist has `NSMicrophoneUsageDescription` and `NSAudioCaptureUsageDescription`. Entitlements: `com.apple.security.device.audio-input`, with hardened runtime on.
- **A6.**
  - Overlay focus behaviour is per section 2 on both OSes.
  - Activation-policy switching works.
  - Commands are one-line forwards.
  - Channels are wired with coalescing.
  - Every item in section 6 is implemented.

## 9. Milestones

| Milestone | Content | Who |
| --- | --- | --- |
| M0 | This plan; `contracts.rs` and platform `lib.rs` written; workspace skeleton | O |
| **M0.5** | **Walking skeleton, proven before any fan-out.** One window plus the overlay panel. Must demonstrate: (1) the non-activating overlay on macOS 26 (and the 27 beta if you have it) and Windows 11, with typing into the question editor; (2) process tap levels, plus silence detection when permission is denied; (3) mic levels; (4) one global hotkey; (5) a keyring round-trip; (6) one streamed Responses answer through a Channel into the Markdown splitter, with a code block and a `$$` equation; (7) overlay idle GPU/energy measured with vibrancy vs solid; (8) a signed build prompting for mic and system audio; (9) whether the isolation pattern builds. Record every result in the decision log. | A2, A5, A6, then you |
| M1 | Core, macOS platform, Windows platform, UI on mocks, packaging, all in parallel | A1–A5 |
| M2 | Integration: engine wired into Tauri; practice loop end to end | A6 |
| M3 | Fresh review, then fixes | A7, A8, A9 |
| M4 | Compile and run loops on Windows (your PC) and Mac (CI + hardware) | you, A8, A9 |
| M5 | Acceptance, signing and notarization, private beta; updater live | you, A5 |
| M6 | Liquid Glass experiment behind a flag; Temml/MathML size experiment | A4, A6 |
| M7 | Hosted backend (`ProctalCloudProvider`), licence keys (Polar/Paddle), metering | new plan |

## 10. Verification

- **Where code can be compiled.** *Update 2026-12-04:* the dev PC has Rust 1.97, Node 26 and network, so agents compile and test their own work locally (Windows targets, core, UI). Only macOS code is written blind and verified on CI/hardware. Compilation happens in three places:
  - **Your Windows PC.** Install Rust (rustup) and Node; run `cargo test -p proctal-core` and `npm run tauri dev`. The core and the whole Windows app build and run on the machine you already use daily, which is a major advantage over the Swift plan.
  - **GitHub Actions.** The Linux job is fast and cheap (core + Vitest). The macOS job builds the `.app`. The Windows job builds the installer. Paste failing logs back to the agents.
  - **A real Mac,** for permissions, tap audio, panel focus, glass and energy. This can't be skipped. TCC grants are tied to a stable code signature, so set up Developer ID signing early (in M0.5) or you'll get repeated prompts and silent failures.
- **Acceptance (M5):**
  - onboarding checks pass;
  - captions appear for a mock-interview video and for the mic;
  - first answer text arrives in under 2 s on the fast model;
  - a practice session yields feedback;
  - the overlay never takes focus from your editor;
  - footprint targets met;
  - the reviewer's out-of-scope grep is clean (`content_protect|contentProtected|sharingType|WDA_EXCLUDE|SetWindowDisplayAffinity`).

## 11. Risks, ranked (from research), and mitigations

1. **Non-activating overlay.** tauri-nspanel's `object_setClass` conversion has reported activation leaks on newer macOS; on Windows, WebView2 clicks activate the window. *Mitigation:* M0.5 item 1. Fallback on mac: a small native `NSPanel` created directly through `objc2`, hosting the WKWebView, owned by A6.
2. **System audio via process taps.** No permission preflight; denied permission gives silent zeros; unsigned builds don't prompt; orphaned taps. *Mitigation:* silence detection, signed dev builds, cleanup on start, onboarding check.
3. **Private API and GPU cost of transparency.** *Mitigation:* public vibrancy only in v1, measured in M0.5, Liquid Glass flagged to M6, Mac App Store not targeted.
4. **Crate churn.** tokio-tungstenite 0.30, rubato 2.0, keyring-core 1.x, cpal loopback rework, tauri-specta avoided. *Mitigation:* exact pins in `Cargo.lock`, upgrades only as deliberate tasks.
5. **Signing and TCC identity, plus webview RAM on Windows (about 140 MB).** *Mitigation:* Developer ID from M0.5. Accept Windows RAM as roughly equal to the WPF build and advertise disk size and responsiveness rather than RAM there.

## 12. Token budget rules

- **Contracts first.** Agents read the contracts, not each other's code.
- **Explicit reading lists.** Each brief names the reference files to read. Nobody explores `C:\Projects\proctal\work`, `.cache` or `dist`.
- **Disjoint file ownership.** No merge passes.
- **Short reports.** Capped at 300 words. Opus reads reports, `REVIEW.md` and targeted greps only.
- **Model routing.** Haiku for config, packaging and mechanical fixes; Sonnet for judgment; Opus for no feature code.
- **Fresh reviewer.** A7 gets the code and this plan, not the agents' reports.
- **One parallel wave per phase.**

### Decision log

| Date | Decision | By | Status |
| --- | --- | --- | --- |
| 2026-12-04 | Separate Rust + Tauri plan alongside the Swift plan | user | accepted |
| 2026-12-04 | State machine in `proctal-core` (Linux-testable), thin `src-tauri` | O | accepted |
| 2026-12-04 | Svelte 5 + ts-rs (not tauri-specta RC); Markdown in the UI with closed-block freezing; Shiki JS engine; KaTeX | O | accepted |
| 2026-12-04 | Public vibrancy in v1; Liquid Glass flagged to M6 | O | accepted |
| 2026-12-04 | Hand-written SSE parser; no async-openai | O | accepted |
| 2026-12-04 | Windows platform built in phase 1 so the developer can run the app daily on their PC | O | accepted |
| 2026-12-04 | Platform traits live in core `contracts.rs`; `proctal-platform` depends on core and only implements them (avoids a crate cycle). Added `ProviderFactory`, `Appearance`, `HistorySink`, single `EngineEvent` stream | O | accepted |
| 2026-12-04 | Agents compile and test locally (toolchain present); max 6 fix loops per agent, then report | O | accepted |
| 2026-12-04 | `capabilities/` and `build.rs` move from A5 to A6: both derive from the command list, one owner avoids a handoff round | O | accepted |
| 2026-12-04 | M0.5 split: Windows-provable items first (wave 1: A1-slice, A3-slice, A4-slice, A5; wave 2: A6). macOS items (A2, NSPanel, energy, signed TCC build) wait for Mac/CI access | O | accepted |
| 2026-12-04 | Windows mic via wasapi (not cpal): one capture loop and uniform endpoint ids with loopback. rubato 5.1 (current) instead of 2.0. keyring-core 1.1 resolved, no fallback. `ProctalError::Capture` added | A3 → O | accepted |
| 2026-12-04 | Core uses reqwest 0.13 (rustls), base64, url. `ProctalError::InvalidEndpoint` added. Reasoning `none` still sent (matches reference); revisit if a model rejects it | A1 → O | accepted |
| 2026-12-04 | UI: Svelte 5.60, Vite 8, Shiki 4.6, KaTeX 0.19 lazy-loaded with plain fallback; per-grammar chunks; `assetsInlineLimit: 0` for CSP fonts. Key account is `api-key` everywhere | A4 → O | accepted |
| 2026-12-04 | src-tauri: tauri =2.13.0; windows created in code (`create:false`) so each gets navigation/new-window guards; isolation pattern ON (builds and runs; hook allow-list still TODO); `signCommand` placeholder removed | A6 → O | accepted |
| 2026-12-04 | User asked for a modern, sleek look: motion may exceed §5's three moments if subtle (≤250 ms) and fully off under reduced motion; modern CSS (OKLCH, light-dark, @starting-style, View Transitions, Popover, container queries) with fallbacks | user → O | accepted |
| 2026-12-04 | Win overlay: tao must always think the overlay is visible; show/hide and WS_EX_NOACTIVATE go through raw Win32 only (tao's style diff otherwise strips WS_VISIBLE). Overlay blurs its focused element when the window loses focus (else the next click re-activates it). Verified by automated Win32 input + WebView2 DevTools (`PROCTAL_CDP_PORT`, debug builds only) | O | accepted |
| 2026-12-04 | Transcription can use its own connection: `transcribe_shared` (default true), `transcribe_provider`, `transcribe_endpoint`, key account `transcribe-api-key` | user → O | accepted |
| 2026-12-04 | Verification and wiring go to Sonnet/Haiku agents; Opus only edits contracts and reviews reports | user | accepted |
| 2026-12-04 | Feature wave (user request): overlay opacity, keyboard "adjust overlay" mode (one global shortcut; arrow keys registered only while active, so the 5-shortcut rule holds), persisted overlay bounds, follow-up questions (`FollowUp`, `Suggestions`, practice follow-ups), spoken-maths → LaTeX, image handling polish | user → O | accepted |
| 2026-12-05 | No tray/menu-bar icon (user). Its actions move into the overlay More menu and main window; macOS becomes a regular Dock app (no LSUIElement). Text size configurable: answer (13–24), captions (11–18), interface scale (90–130%) | user → O | accepted |
| 2026-12-04 | One shared IPv4-first resolver (hickory-resolver, `Ipv4thenIpv6`, fallback `lookup_host` sorted) for reqwest and the realtime WS: AAAA lookups stalled ~8 s on the dev PC; tests went ~9.8 s → ~1.3–2.4 s | A1 → O | accepted |
| 2026-12-04 | M1 merged: realtime GA transcription (local gate, server VAD off, 25 min rotation), engine + practice + stores + import, all UI pages on mocks. Contract adds: `StartPractice.mix`, `NothingToAnswer`, `NoAnswerCaptured`, `EngineEvent::Reconnecting`. `Partial.text` = full text so far | A1a/A1b/A4 → O | accepted |

## 13. Sources

Tauri: https://v2.tauri.app/release/ · https://v2.tauri.app/develop/calling-frontend/ · https://v2.tauri.app/plugin/updater/ · https://v2.tauri.app/plugin/global-shortcut/ · https://v2.tauri.app/reference/config/ · https://v2.tauri.app/security/ · https://v2.tauri.app/concept/inter-process-communication/isolation/ · https://v2.tauri.app/distribute/sign/macos/ · https://v2.tauri.app/distribute/sign/windows/ · https://v2.tauri.app/distribute/windows-installer/ · https://v2.tauri.app/develop/tests/webdriver/ · https://github.com/tauri-apps/tauri/issues/7068 · https://github.com/tauri-apps/tauri-docs/issues/463 · https://github.com/tauri-apps/tao/pull/1358 · https://github.com/specta-rs/tauri-specta
Panels and glass: https://github.com/ahkohd/tauri-nspanel · https://github.com/ahkohd/tauri-nspanel/pull/139 · https://docs.rs/window-vibrancy · https://github.com/hkandala/tauri-plugin-liquid-glass
Audio: https://developer.apple.com/documentation/coreaudio/capturing-system-audio-with-core-audio-taps · https://deepwiki.com/fastrepl/hyprnote/4.1-audio-capture-system · https://dev.to/baur_442c4cd/5-weird-bugs-i-hit-capturing-system-audio-cross-platform-rust-tauri-5el8 · https://github.com/RustAudio/cpal/pull/1441 · https://github.com/HEnquist/wasapi-rs · https://docs.rs/rubato
Networking and secrets: https://lib.rs/crates/tokio-tungstenite · https://github.com/64bit/async-openai · https://lib.rs/crates/keyring-core · https://lib.rs/crates/sseer
Capture and documents: https://github.com/nashaofu/xcap · https://github.com/yfedoseev/pdf_oxide
Frontend: https://github.com/thetarnav/streaming-markdown · https://github.com/vercel/streamdown · https://developer.chrome.com/docs/ai/render-llm-responses · https://shiki.style/guide/regex-engines · https://temml.org/docs/en/comparison · https://webkit.org/blog/17862/webkit-features-for-safari-26-4/
Benchmarks: https://dawloom.com/blog/tauri-vs-electron-vs-wpf-benchmark/ · https://www.gethopp.app/blog/tauri-vs-electron · https://betterstack.com/community/guides/scaling-nodejs/tauri-vs-electron-vs-deno-vs-electrobun/
Security precedent: https://www.hacktron.ai/blog/cluely-malware
