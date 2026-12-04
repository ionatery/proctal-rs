# Proctal end-to-end audit (running app, Windows 11)

Build: `target/debug/proctal.exe`, driven over CDP (port 9222) plus real window clicks and hotkeys. Screenshots are in `%LOCALAPPDATA%\Temp\proctal-e2e\shots\` (not in the repo).

## Verdict

The core loop works against the real Azure models: Ask, streaming, KaTeX, code highlighting, captions from loopback audio, image answers, context CRUD, history and shortcut validation all pass. There are 4 real bugs worth fixing before release. The worst is the practice counter, which reads "2 of N" on the first question. Engine errors are never shown in the main window, and "Clear transcript" does not clear the caption rail. Visual polish is generally good in light and dark. The remaining issues are minor.

Pass 11, partial 2 (flows 1 and 7), fail 0 of 13 flows. Flows 4 and 7 contain bugs that don't fail the flow outright.

## Flow results

| # | Flow | Result | Observations |
|---|------|--------|--------------|
| 1 | Onboarding | PARTIAL | Not exercised at runtime. Emptying the endpoint (or touching the config or keychain) was blocked as destructive. Code path read: `App.svelte` shows onboarding when `endpoint` is empty or `secretHas('api-key')` is false. Not visually reviewed. |
| 2 | Connection page and tests | PASS | Values show correctly. Test answer: 1919 ms (the UI shows "Connected. First token in 1790 ms."). Test transcription: 2766 ms. |
| 3 | Overlay Ask streaming | PASS | The real model streams. Skeleton shows while thinking, then Markdown. KaTeX renders: 3 `.katex` elements including 1 `.katex-display`, and no raw `$$` in the text. Code is highlighted with a language label. The Copy button works with a real click: the label becomes "Copied" and the clipboard holds the code. Links render as `<button>` elements. Concise mode produces no headings, so no heading was produced in my runs. Light and dark both checked. |
| 4 | Captions | PASS with bugs | Listen goes Idle, Connecting, Listening. Interviewer captions stream from the SAPI speech. The sentence split into 2 turns, one garbled ("Read with your manager"). Answer used only the last turn. See Bugs 3, 4 and 5. |
| 5 | Images | PASS | `add_image` with a canvas PNG returned a thumbnail event (JPEG data URL). "Answer from images" returned the correct "A) 10". |
| 6 | Context | PASS | Imported a résumé and a JD with raw bodies. Kinds guessed correctly (Résumé, JobDescription). Edited title and text and saved (verified with `list_documents`). Delete shows an inline confirm. Test docs removed. Minor: titles keep the `.txt` extension, and saving gives no visible confirmation. |
| 7 | Practice | PARTIAL, bugs | Question and ring timer show in both windows. Submit with no speech gives `NoAnswerCaptured`, shown only in the overlay. Feedback view not produced (no mic speech). See Bugs 1, 2 and 6. |
| 8 | History | PASS | With save_history on, 2 answers were saved. Search works (match, no-match, clear). Row click opens a detail view. Delete works. Restored to off. `history.jsonl` created by the run was removed. |
| 9 | Shortcuts | PASS | Shows 5 rows (practice "Not set"). Recording a duplicate combo shows an inline "Already used by another Proctal shortcut." on both rows and "Fix the conflicts to save." Not saved; original hotkeys verified unchanged. |
| 10 | Audio | PASS | Output (8 devices) and input (4) lists populate. During Test, the system meter moved (about 7 to 21). The mic meter stayed 0, as expected with no acoustic mic input. |
| 11 | Window behaviour | PASS | Closing the main window (WM_CLOSE) hides it and the process stays. `show_main_window` brings it back. Ctrl+Shift+Space toggles the overlay (the first two presses seemed delayed or ignored; later presses were reliable). `data-glass` is `none` on main and `mica` on the overlay. The tray menu was not clicked. |
| 12 | Visual review | PASS with issues | See Visual issues. Overlay checked at 620 and at a real 400px width (real window resize) in idle, ask, tray, listening, answering and practice states. Main pages checked in dark and light. |
| 13 | App log | PASS | The run logged only startup lines and hotkey registration, with no WARN or ERROR. Earlier sessions show "hotkey not registered: already registered" warnings from a stale instance. The log records nothing at runtime (no provider, transcription or `NoAnswerCaptured` events), so it is thin for diagnosing field issues. |

## Bugs

1. **High: practice counter off by one.** Steps: Start practice (count 2 or 5), read the kicker on the first question. Expected "Behavioural · 1 of 2". Actual "2 of 2" (and "2 of 5"). Cause: `prompt/practice.rs:247` sets `index: i as u8 + 1` (1-based), and both `Overlay.svelte:209` and `PracticePage.svelte:47` add 1 again. `last={q.index + 1 >= q.total}` is therefore also true one question early, so the first of 2 questions is treated as last. Screenshots: `practice-active-dark.png`, `ov-practice-dark.png`.
2. **Medium: the main window never shows engine errors.** Steps: Practice, Submit answer with no speech. Expected a visible message in the Practice page. Actual: the overlay shows "No answer was captured..." but the main Practice page shows nothing (screenshot `practice-submit-dark.png`). With the overlay hidden, Submit appears to do nothing.
3. **Medium: "Clear transcript" does not clear the caption rail.** The engine buffer is cleared (`actor/mod.rs:382`) but `store.captions` in `engine.svelte.ts` is only reset on a practice `Question` event. Old captions stay visible, and practice captions persist after End session.
4. **Medium: blank and hallucinated caption turns.** The mic stream produced rows with an empty body (the speaker label "You" with no text) and non-English hallucinations ("말했다", "와") on near-silence, despite `language=en`. Filter empty or finalised-empty turns. Screenshot: `vis-ov-practice-dark-400-real.png`.
5. **Medium: a single spoken sentence was split into 2 turns, and Answer used only the last.** "Tell me about a time you disagreed with your manager." became "Tell me about a time you disagreed" and "Read with your manager" (reproduced twice, and once as 3 turns). The answer was generated for only "Read with your manager". The model inferred the intent from context, but assembly should merge adjacent same-speaker turns within a short window. This may partly be SAPI pause behaviour. Screenshot: `ov-answer-from-captions.png`.
6. **Low: stale error notice.** The `NoAnswerCaptured` notice stays in the overlay after End session until dismissed.
7. **Low: stale answer during practice.** The previous answer stays rendered under the practice question in the overlay (`ov-practice-dark.png`). The empty-state text "Press Answer, or start listening..." also shows during practice (`vis-ov-practice-light-400.png`).
8. **Low: coding-language select has a duplicate.** The options are "Python" (injected from the saved pref) plus "python", "javascript", "c++", "c#", "sql" and so on, all lowercase. The stored value "Python" does not match the lowercase ids, so the select shows a duplicate with inconsistent casing.
9. **Low (not a defect): the UI does not pick up out-of-band pref changes.** My `set_prefs` call via invoke was not reflected in the open main window until reload. Only relevant to external or multi-window edits.

## Visual issues

| Page / state | Element | Issue | Suggested fix | Screenshot |
|---|---|---|---|---|
| Overlay at 400px | Toolbar pills | Labels collapse to icons only. The Listen pill is just a grey dot, which is ambiguous and gives no clear Listening state at a glance. | Keep an icon for Listen (mic) and colour it when active. | `vis-ov-idle-dark-400.png`, `vis-ov-practice-dark-400-real.png` |
| Overlay | Listen pill | The pill widens when Listening and shifts the other pills (about 16px layout shift). | Fix the pill width or reserve space. | `ov-listening-captions-dark.png` |
| Overlay, thinking | Question and skeleton | The question text floats mid-panel with the skeleton far below (not top-anchored). It jumps to the top when the answer arrives. | Anchor the question at the top. | `ov-midstream2-dark.png` |
| Overlay answer | Inline code | Inline code chips have padding, so punctuation reads as `[1] , [2] ,`. The `<=` in code renders as a "≤" ligature. | Trim chip margin; disable ligatures in code. | `ov-midstream3-dark.png`, `ov-end-top-dark.png` |
| Overlay answer, 400px | Code block and table | Code lines are clipped with no scroll hint. Tables shrink to content, leaving empty space on the right of a full-width border. | Add a scroll fade or scrollbar; make the table `width:100%`. | `vis-ov-answer-dark-400-mid.png`, `vis-ov-answer-dark-400-bot.png` |
| Overlay | Image thumbnail | Thumbnail is about 80x45 with unreadable content. | Larger thumbnails or a hover preview. | `ov-image-dark.png` |
| Overlay | Caption rail (400px) | With many captions the rail takes about 35% of the height and covers the top of the answer. | Cap at 2-3 rows when an answer is present. | `vis-ov-answer-dark-400-mid.png` |
| Context | Save feedback | No visible "Saved" confirmation. The Save button just dims. | Toast or inline "Saved". | `context-saved-dark.png` |
| Connection | Layout | Test connection, Save and API key sit at the very bottom, below the fold. The API key sections come after Save. | Move API key up, near Provider. | `conn-test-dark.png` |
| Home | Connection card | "Connected to Azure OpenAI." is reported from config only (not tested) and the card has extra empty bottom padding. | Reword to "Azure OpenAI configured". | `home.png` |
| Disabled primary buttons | Save, Save shortcuts, Save instructions | Disabled state is a low-contrast tan with white text (light theme), and looks similar to enabled. | Stronger disabled style. | `vis-main-Answers-bottom-light.png` |
| History | Date format | The list uses "8:33 pm" but the detail shows "4/12/2026, 8:33:24 PM" (ambiguous US date). | Use a consistent locale format. | `history-expand.png` |
| Light theme | Scrollbar | The light theme shows a native arrow scrollbar, unlike the slim dark one. | Style both consistently. | `vis-main-Answers-bottom-light.png` |

Notes on method: CDP screenshots of the overlay do not include the Windows Mica backdrop, so translucent areas look grey. Real captures (`cap.ps1`, `*-real.png`) were used for the dark overlay. Light-theme overlay shots come from CDP emulation, because changing the OS theme was blocked. Screenshots named `vis-ov-*-dark-*` (CDP) can look washed out for that reason, not because of an app bug.

## Cleanup

- Appdata restored to the backup (`diff` clean); the extra `history.jsonl` the run created was removed.
- Test docs (E2E résumé and JD) deleted; history entries deleted; save_history restored to false; hotkeys unchanged.
- API keys and the keychain were not touched.
- The CDP instance was killed and the app relaunched without the CDP env var; it is running.
