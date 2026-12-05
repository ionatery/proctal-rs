# Try Proctal on a Mac (no Rust or Node needed)

1. On GitHub open Actions, the latest CI run, then download the artifact `Proctal-macos.zip` (an Apple silicon build) and unzip it twice (GitHub wraps it once more) to get `Proctal.app`.
2. In Terminal, in the folder holding it, run `xattr -dr com.apple.quarantine Proctal.app` (the build is ad-hoc signed, not notarized), then move it to Applications.
3. Open it. It starts as a menu-bar app; use the menu-bar icon, and the Dock icon appears while the main window is open.
4. Grant Microphone when asked, then in System Settings, Privacy & Security, enable Proctal under Screen Recording and under Audio Capture (system audio) and relaunch it.
5. If a permission was refused or stale after an update, run `tccutil reset All com.proctal.app` and open the app again.

Before testing, the code spots still to confirm on a Mac are marked `// VERIFY:` (search the repo for that text).
