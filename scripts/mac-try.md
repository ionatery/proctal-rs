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

The defaults are bare function keys: F5 capture, F6 navigate, F7 adjust, F8 show/hide,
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
- [ ] Shortcuts page shows F5 for Capture and F6–F10, F12 for the rest; recording a bare F-key (e.g. F4) is accepted.

**Global shortcuts (with TextEdit focused the whole time)**
- [ ] F8 hides and shows the overlay; TextEdit keeps the cursor and you can keep typing.
- [ ] F9 starts listening (captions appear for a video's speech), F9 again stops.
- [ ] F5 attaches a screenshot; open it (click the thumbnail): colours look right (no
      red/blue swap) and the Proctal overlay is NOT in it of the display the pointer is on ("1 of 6" under captions).
- [ ] F10 with only a screenshot: answer explains the screenshot.
- [ ] Play a video asking a question, then F5 and F10 quickly: the answer addresses the
      spoken question and uses the screenshot.
- [ ] F10 with nothing heard and no screenshot: "nothing to answer" style notice.
- [ ] F12 starts a practice session.

- [ ] Turn off Screen Recording for Proctal, press F5: a clear message appears (no crash).
      Turn it back on and relaunch Proctal before continuing.
- [ ] Click Ask in the overlay and type: text goes into the box while TextEdit stays the
      frontmost app (menu bar still says TextEdit).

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
