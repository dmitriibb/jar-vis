# Build Jar-vis Desktop on macOS

To install, run `scripts/install-desktop-macos.sh` as described in [INSTALL.md](INSTALL.md). It does the steps below and
the setup after them. This page describes the manual build.

Install the tools on the Mac and sign in to [OpenCode](https://opencode.ai) with `opencode auth login`.

```sh
xcode-select --install
brew install cmake node rustup
rustup-init -y
cd assistant/app
npm ci
npm run tauri build -- --bundles app,dmg
```

Move the built app from `assistant/app/src-tauri/target/release/bundle/macos/` to Applications. The app runs in the menu bar and shows the desktop pet.

- Choose your Jar-vis data and projects folders in the first-launch wizard and download the speech models.
- Grant microphone permission for voice. For the global Right Command hotkey, grant Accessibility under System Settings → Privacy & Security, then restart Jar-vis. Unsigned rebuilds may require granting it again.
- If the global listener fails, try the pet's hold-to-talk action or enable the microphone button under Settings → General.

A successful macOS build and a physical voice round trip remain open in the project records. See [Desktop tests](docs/TESTING.md).
