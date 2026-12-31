<div align="center">

<p><img src="docs/hero.png" width="100%" alt="Glide Mac. A liquid glass mouse cursor for macOS that glides."></p>

[![Latest version](https://img.shields.io/github/v/release/KEX001/glidemac?style=flat-square&label=version&labelColor=1b1f28&color=56617a)](https://github.com/KEX001/glidemac/releases/latest)
![macOS](https://img.shields.io/badge/macOS-Apple%20Silicon-56617a?style=flat-square&labelColor=1b1f28)
![Made with Rust](https://img.shields.io/badge/made%20with-Rust-56617a?style=flat-square&labelColor=1b1f28)
[![MIT licence](https://img.shields.io/badge/licence-MIT-56617a?style=flat-square&labelColor=1b1f28)](LICENSE)

Your normal cursor jumps. **Glide Mac** flows, with a soft, springy motion — ported from [fr4gout/glide](https://github.com/fr4gout/glide) for macOS.

<a href="https://github.com/KEX001/glidemac/releases/latest"><img src="docs/download.png" width="220" alt="Download Glide Mac"></a>

[Features](#features) · [Install](#install) · [Shortcuts](#shortcuts) · [Privacy](#privacy) · [Build it yourself](#build-it-yourself)

<img src="docs/glide.webp" width="100%" alt="The cursor gliding around, changing shape and material, with a focus timer and badges">

</div>

## Features

### Four materials

Glass bends what is behind it (when Screen Recording permission is granted). Badges, click effects, and the focus timer always match the material you pick.

<img src="docs/cards.png" width="100%" alt="The cursor in glass, metal, ink and clay">

### Every cursor glides

Arrow, pointing hand, text I-beam, open hand, crosshair, resize, and loading cursors are all redrawn with smooth spring physics.

<img src="docs/cursors.png" width="100%" alt="Arrow, hand, text, loading, done, zoom in and out, open and grabbing hand, move, resize, not allowed, crosshair, help and up arrow in glass">

### Easy to see

**High contrast** is a black and white cursor with a thick edge that shows on anything and adapts over dark backgrounds.

<img src="docs/contrast.png" width="100%" alt="High contrast cursors on something light and something dark">

**Real mouse position** puts a small dot on the exact spot while the cursor catches up. **Badges** tell you things right beside it.

<img src="docs/dot.png" width="100%" alt="A dot ahead of the glass cursor, and the Typing badge beside the text cursor">

### And the small things

| Feature | What it does |
|:--|:--|
| **Three feels** | Crisp, Smooth or Liquid, with a slider for how much it glides |
| **Any size** | From 50% to 300% |
| **Badges** | Typing, Caps Lock, Copied, Keyboard language, and Microphone status (CoreAudio) |
| **Focus timer** | A drop of water next to the cursor that slowly empties |
| **Scroll bead** | The cursor stretches and a small bead rolls beside it |
| **Shake to find** | Lost the cursor? Shake the mouse |
| **Calm** | It breathes when it rests, and respects macOS Reduce Motion |

### Pure Black & White UI

One Settings window with every option, and a compact Quick Panel in the menu bar — styled in true black and pure white, following your macOS appearance or the look you choose.

## Install

1. Download `GlideMac_1.2.0.dmg` (or `.zip`) from the [latest release](https://github.com/KEX001/glidemac/releases/latest).
2. Drag **Glide Mac.app** into **Applications**.
3. Open **Glide Mac.app**.
   - If macOS Gatekeeper warns that the app is from an unidentified developer, right-click **Glide Mac.app** → **Open** (or allow it in **System Settings → Privacy & Security**).
4. Click the **Glide Mac** icon in the menu bar for the Quick Panel, or right-click (`Ctrl`+click) it for **Settings...** and quick toggles.

> [!NOTE]
> For real-time glass refraction over other app windows, grant **Screen Recording** permission to **Glide Mac** in **System Settings → Privacy & Security → Screen & System Audio Recording**. Without it, Glass still renders cleanly as frosted glass.

## Shortcuts

| Keys | What they do |
|:--|:--|
| <kbd>Ctrl</kbd> + <kbd>Option</kbd> + <kbd>G</kbd> | Glide Mac on or off |
| <kbd>Ctrl</kbd> + <kbd>Option</kbd> + <kbd>=</kbd> or <kbd>-</kbd> | Bigger or smaller |
| <kbd>Ctrl</kbd> + <kbd>Option</kbd> + <kbd>F</kbd> | Start or stop the focus timer |
| <kbd>Ctrl</kbd> + <kbd>Option</kbd> + <kbd>M</kbd> | Mute or unmute the microphone |

## Privacy

Nothing about you leaves your Mac.

- **Microphone:** Glide Mac never records audio. It reads only the macOS CoreAudio default input mute/running state.
- **Keyboard:** The typing badge only checks event timing and modifier flags, never which keys you press. Glide Mac never reads clipboard contents.
- **Screen:** When Screen Recording permission is granted, Glass only samples the small region around the cursor in memory. Nothing is saved or sent anywhere.
- **Internet:** Update checks query `https://github.com/KEX001/glidemac/releases` if enabled under App.

## Good to know

- **Dock & Menu Bar:** macOS WindowServer manages the system cursor directly inside the Dock and Menu Bar, so the system arrow may appear alongside Glide Mac there. Everywhere else across your desktop and apps, the system cursor stays hidden.

## Build it yourself

Requirements: macOS with Xcode Command Line Tools and Rust (`cargo`).

```sh
sh installer/build_mac.sh
```

The signed app bundle appears at `release/Glide Mac.app`.

---

<div align="center">

Ported from [fr4gout/glide](https://github.com/fr4gout/glide) · [All releases](https://github.com/KEX001/glidemac/releases) · [MIT licence](LICENSE)

<sub>The font is Onest, under the SIL Open Font License.</sub>

</div>
