# Try Proctal on a Mac (no Rust or Node needed)

Apple silicon, macOS 14.2 or later.

## Install

1. Download `Proctal-macos-arm64.dmg` from the latest [release](../../releases) (a single file).
   Without a release, or to test a pull request, use the `Proctal-macos-dmg` artifact of that
   CI run (GitHub zips it once): open the PR → Checks → the CI run → Artifacts, or with the
   GitHub CLI: `gh run download <run-id> -n Proctal-macos-dmg`.
2. Open the .dmg and drag Proctal to Applications (replace an older copy).
3. The build is ad-hoc signed, not notarized, so clear the download flag once in Terminal:
   `xattr -dr com.apple.quarantine /Applications/Proctal.app`
   (or open it, then allow it in System Settings, Privacy & Security, "Open Anyway").
4. Open Proctal. Grant Microphone when asked. In System Settings, Privacy & Security, enable Proctal
   under Screen Recording and Audio Capture (system audio), then reopen it.
5. If a permission was refused or is stale after an update: `tccutil reset All com.proctal.app`.

## Before testing the keyboard shortcuts

The defaults are bare function keys: F3 answer from images only, F4 interact with the
overlay (type in it), F5 capture,
F6 navigate, F7 adjust, F8 show/hide,
F9 listen, F10 answer, F12 practice. (Capture is F5 rather than F11 because macOS keeps F11
for Show Desktop.)

- F-keys on a Mac keyboard control brightness, media and volume by default. Either hold
  **Fn** (Globe) with each key, or turn on System Settings → Keyboard → Keyboard Shortcuts →
  Function Keys → "Use F1, F2, etc. keys as standard function keys".
- A system shortcut wins over an app's. If one of these keys does nothing, check System
  Settings → Keyboard → Keyboard Shortcuts for a clash (F11 is Show Desktop there by default).
- Have a second app with a text field open (TextEdit) to check the overlay never steals focus.

## Test checklist

Tick each line; anything that fails, note what you pressed and what you saw.

**Setup**
- [ ] Onboarding: Connect (endpoint, models, key) → Test connection succeeds.
- [ ] Permissions step: microphone meter moves when you speak; system audio meter moves when
      a video plays.
- [ ] Shortcuts page shows F4 for "Interact with the overlay", F5 for Capture and F6–F10, F12 for
      the rest; recording a bare F-key (e.g. F2) is accepted, and choosing a key already used
      by another row is flagged as a conflict.

**Global shortcuts (with TextEdit focused the whole time)**
- [ ] F8 hides and shows the overlay; TextEdit keeps the cursor and you can keep typing.
- [ ] F9 starts listening (captions appear for a video's speech), F9 again stops.
- [ ] F5 attaches a screenshot; open it (click the thumbnail): colours look right (no
      red/blue swap) and the Proctal overlay is NOT in it of the display the pointer is on ("1 of 6" under captions).
- [ ] F10 with only a screenshot: answer explains the screenshot.
- [ ] F3 after a spoken question plus a screenshot: the answer is about the screenshot only
      (F10 would address the spoken question too). F3 with no screenshot: "Add an image first".
- [ ] Play a video asking a question, then F5 and F10 quickly: the answer addresses the
      spoken question and uses the screenshot.
- [ ] F10 with nothing heard and no screenshot: "nothing to answer" style notice.
- [ ] F12 starts a practice session.

- [ ] Turn off Screen Recording for Proctal, press F5: a clear message appears (no crash).
      Turn it back on and relaunch Proctal before continuing.
- [ ] Click on the overlay: the click goes to the window underneath (the overlay is
      click-through), and TextEdit stays the frontmost app.

**Focus mode (F4)**
- [ ] F4: the overlay gets an orange outline, becomes clickable (buttons work, the top bar
      drags it, edges resize it), and the Ask box opens and takes typing, while the menu bar
      still says TextEdit.
- [ ] Enter sends the question and ends focus mode; typing goes to TextEdit again.
- [ ] F4, then Esc: the mode ends and clicks pass through again. F4 twice: on, then off.
- [ ] With a practice follow-up box open, F4 types into that box instead.
- [ ] In focus mode press F6 or F7: focus mode ends and that mode starts.
- [ ] Quit and reopen Proctal: focus mode is off (only the F4 key itself is saved).

**Navigate mode (F6)**
- [ ] F6: a "Navigate overlay" hint appears and Answer is outlined.
- [ ] Tab / → move the outline right; Shift+Tab / ← move it left.
- [ ] Enter on Capture attaches a screenshot; Enter on ⋯ opens the menu with its first item
      outlined; Enter on "Remove images" clears screenshots.
- [ ] With a long answer, ↑ ↓ PgUp PgDn Home End scroll it.
- [ ] Esc removes the hint; Tab in TextEdit works normally again.
- [ ] Holding Tab or PageDown moves only one step per press (macOS does not repeat global
      shortcuts); tapping repeatedly works.
- [ ] Leave navigate mode idle 20 s: the hint disappears by itself.
- [ ] Enter on Ask: the typing box opens and takes typing (navigate mode ends).
- [ ] The whole time, TextEdit stays the active app (its title bar stays highlighted).

**Adjust mode (F7)**
- [ ] Arrows move the overlay, Cmd+arrows nudge, Shift+arrows resize, + / − change
      opacity, [ / ] change text size, Esc finishes. Position is kept after relaunch.
- [ ] Lowering opacity makes the whole overlay see-through: the window behind it (and the
      glass itself) shows through, not just fainter text.
- [ ] The whole time, TextEdit stays the active app.

**Hide from screen sharing**
- [ ] Settings → Overlay → turn on "Hide from screen sharing". Take a screenshot
      (Cmd+Shift+3) or start a QuickTime screen recording or a Zoom/Meet screen share:
      the overlay is missing from the result while still visible on your screen.
- [ ] Turn it off: the overlay appears in a new screenshot again.
- [ ] Note your macOS version with the result: newer macOS releases may ignore this setting
      for some capture apps.

**Other macOS checks**
- [ ] Close the main window, click the Dock icon: the main window comes back.
- [ ] Settings → Audio, "open settings" for system audio opens Privacy & Security → Audio
      Capture (on 14.2/14.3, the Privacy & Security page).
- [ ] With two displays, F5 captures the display the pointer is on.

**Upgrade from an older build (only if you had one installed)**
- [ ] Shortcuts left on the old defaults (Cmd+Shift+…) now show as F-keys; any you had
      customised are unchanged.

Code spots still to confirm on a Mac are marked `// VERIFY:` (search the repo for that text).
