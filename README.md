<img src="Resources/Tactpair.svg" width="88" alt="Tactpair icon">

# Tactpair

Set up an **Endgame Gear KB65HE** and a **Glorious Model D- Wireless** on an Apple silicon Mac. Remap keys and mouse buttons, adjust the mouse lighting, and test the result in one native window.

![Tactpair's Devices page with a keyboard and a mouse in demo mode](docs/screenshots/devices.png)

[Keyboard](docs/screenshots/keyboard.png) · [Mouse](docs/screenshots/mouse.png) · [Lighting](docs/screenshots/lighting.png) · [Profiles](docs/screenshots/profiles.png) · [Diagnostics](docs/screenshots/diagnostics.png) · [Firmware](docs/screenshots/firmware.png)

## Try it first

This is a **source release**. Build on Apple silicon with macOS 14 or later, Xcode Command Line Tools, Python 3 and [rustup](https://rustup.rs/). Run the following in the repository root.

```sh
rustup toolchain install 1.99.0 --profile minimal --component clippy,rustfmt
bash scripts/build_app.sh --preview
open "build/Tactpair Preview.app"
```

The demo uses sample data and keeps changes in memory. To inspect your own devices and try edits without changing their settings, quit the demo and run the device preview.

```sh
bash scripts/build_app.sh --device-preview
open "build/Tactpair Device Preview.app"
```

The device preview queries USB and reads the selected Karabiner profile. It simulates edits, including lighting and login items. The firmware release check can contact GitHub. External links open in your browser.

## Use your devices

Install [Karabiner-Elements](https://karabiner-elements.pqrs.org/) and finish its driver setup for remapping. For the mouse, start with a USB data cable. The receiver path has less hardware coverage. Quit other utilities managing the same devices or rules before starting the regular app.

```sh
bash scripts/build_app.sh
bash scripts/install_app.sh --install
open "$HOME/Applications/Tactpair.app"
```

The installer verifies the local bundle before copying it. Quit Tactpair and use `--replace` to update an existing installation. Local builds use an ad hoc signature by default. They have no Developer ID notarization. macOS can limit login items for a local build.

| Page | What to do |
| --- | --- |
| ⌘1 Devices | See device status. Press ⌘R to refresh. |
| ⌘2 Keyboard | Pick a highlighted key on the Swiss ISO diagram. Review the changes before applying. The virtual keyboard type becomes ISO for the whole selected Karabiner profile. |
| ⌘3 Mouse | Assign wheel click, Back and Forward using the diagram or rows. Debounce is a separate 4–16 ms device setting with readback. |
| ⌘4 Lighting | Preview mouse colors, brightness, effects and timing. Saving a draft is local. Applying sends it to the active onboard profile. Check the result visually because RGB cannot be read back. |
| ⌘5 Profiles | Save up to 32 named layouts. Loading edits drafts. Applying both drafts enables automatic layout. Review community rules before activation. |
| ⌘6 Diagnostics | Focus the test area to check twelve keyboard and mouse signals. Press Escape to stop. A remapped button may produce a shortcut. |
| ⌘7 Firmware | Check the original KB65HE release and read the installed mouse version. Follow the manufacturer's update instructions below. |
| ⌘, Settings | Manage automatic layout, login startup and driver setup. |

The regular app can stay in the menu bar after you close its window. Use ⌘Q to quit. Automatic layout can reconcile previously applied mappings when devices connect or disconnect. To uninstall, first disable login startup and use **Profiles → Remove Tactpair mappings** to restore changes across managed profiles. Then quit and remove the app. This leaves any mouse hardware settings in place.

### Firmware

Tactpair never flashes a device or downloads firmware images. Verify the exact model before using vendor software. Quit Tactpair and other device managers before starting an updater.

- **Original KB65HE** — Check release looks up [Endgame Gear's latest release](https://github.com/EndgameGear/KB65HE/releases/latest). Read the installed version and perform the update with the [official Windows utility](https://endgamegear.com/pages/kb65he-downloads). The KB65HE 8K is a different model.
- **Model D- Wireless** — Copy the installed version. Use [Glorious CORE](https://www.gloriousgaming.com/pages/software) to check availability and update. Check the vendor's operating system and device support first. Reopen Tactpair and compare the new reading with the saved version.

DPI, polling rate, lift-off distance, keyboard lighting, actuation, Rapid Trigger and SOCD controls are outside the current device support.

## Local data

Tactpair stores its settings in `~/Library/Application Support/org.tactpair.studio/studio-v4.json`. It updates managed rules in `~/.config/karabiner/karabiner.json` using a local transaction journal and recovery copies. A conflicting profile can pause automatic changes. Resolve the conflict before reapplying.

If you previously used Mac Peripheral Studio, quit that app first. Tactpair has a separate settings directory. It can recognize matching managed rules, but private layouts, drafts and preferences from other bundle identifiers do not automatically move over. Check the device preview before changing an existing setup.

Diagnostics only receives input in its focused test area. There is no global key logger or analytics service. A requested release check contacts GitHub. Activating a community preset downloads the selected rules from the [Karabiner catalog](https://github.com/pqrs-org/KE-complex_modifications) for validation. Keep local configuration files and hardware reports private.

## Development

Written in Rust with [GPUI Kit](https://github.com/longbridge/gpui-kit) and IOKit. The Cargo target retains the name `mac-peripheral-studio`. See [Contributing](CONTRIBUTING.md), [Security](SECURITY.md) and the [release checklist](docs/RELEASE.md).

Licensed under [Apache-2.0](LICENSE). See [third-party notices](Resources/THIRD_PARTY.txt) and [icon licenses](Resources/LICENSE-LUCIDE). Tactpair is an independent project. Device names identify compatible hardware. Vendor software, firmware and Karabiner-Elements are distributed separately.
