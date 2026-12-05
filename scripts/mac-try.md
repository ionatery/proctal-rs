# Try Proctal on a Mac (no Rust or Node needed)

Apple silicon, macOS 14.2 or later.

1. Download `Proctal-macos-arm64.dmg` from the latest [release](../../releases) (a single file).
   Without a release, use the `Proctal-macos-dmg` artifact of the latest CI run (GitHub zips it once).
2. Open the .dmg and drag Proctal to Applications.
3. The build is ad-hoc signed, not notarized, so clear the download flag once in Terminal:
   `xattr -dr com.apple.quarantine /Applications/Proctal.app`
   (or open it, then allow it in System Settings, Privacy & Security, "Open Anyway").
4. Open Proctal. Grant Microphone when asked. In System Settings, Privacy & Security, enable Proctal
   under Screen Recording and Audio Capture (system audio), then reopen it.
5. If a permission was refused or is stale after an update: `tccutil reset All com.proctal.app`.

Code spots still to confirm on a Mac are marked `// VERIFY:` (search the repo for that text).
