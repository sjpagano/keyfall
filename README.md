# Piano Visualizer

A piano MIDI visualizer built for minimum latency: native Rust, GPU rendering through DirectX 12 (wgpu),
direct Windows MIDI input, and a built-in SoundFont piano so you hear and see each note right away.

## Run it (Windows)

1. Unzip `piano-viz-windows.zip` anywhere, e.g. `Documents\PianoViz`.
2. Plug in your keyboard (USB MIDI). Close other apps that use it (SeeMusic, a DAW), because Windows MIDI
   lets only one app open a device at a time.
3. Double-click `piano-viz.exe` and play. It opens as a normal window (no console). If something
   goes wrong, check **Settings > About** or `piano-viz.log` next to the exe.
4. Press **Tab** (or click *Settings* in the top-right corner) to open the settings menu.

No keyboard handy? Run `piano-viz.exe --demo` (or `--demo --preset 2`) to watch it play itself.
Drag any `.mid` file onto the window to play it with falling notes, or run `piano-viz.exe song.mid`.

The window title shows what's connected, the FPS, and **note->GPU** latency: the time from the MIDI
message arriving to the frame being handed to the GPU, which is typically well under 1 ms.

## Settings menu (Tab)

Everything is adjustable live from the menu, and changes save automatically:

- **Presets**: one-click looks; save your own.
- **Learn**: play along with a score or wait mode, a scrolling sheet-music staff, practice loops,
  and watching your take back with mistakes marked.
- **Notes**: look (solid glow, neon tube with a white-hot core, glass, gem, hollow outline), speed,
  fade, sustain-pedal growth, roundness, gap, outline, brightness, glow, hit flash, rim light, gradient.
  Procedural textures that travel with each note (crystal facets, flowing plasma, marble veins,
  frost, silk sheen, stardust, water caustics), a rounded 3D bevel with a specular glint, inner glow, notes that
  heat up as they near the keys, and a white-hot band where a sounding note touches the keys.
  Optional own glow color and outline color.
- **Colors**: per hand (with split point), single, velocity, rainbow, by note name, circle of fifths,
  per MIDI channel, or by height on screen (notes shift color as they fall); saturation/hue;
  soft-note dimming.
- **Keyboard**: position, key length, key range (88/76/61/49), key colors, realistic or flat look,
  key lighting (note color or your own back-to-front gradient), press depth,
  hit line, LED strip, horizon glow, light spilling into the keys, flares, star flares on each hit,
  light beams.
- **Effects**: smoke (a GPU fluid simulation: colored smoke rises from the keys, swirls, and is
  stirred by rising notes, with volumetric lighting and self-shadowing), particles (dots, sparks that
  streak with speed, flickering embers, four-point star glints; note,
  fire, white or a two-color fade; curling flame streams; twinkle, burst, stream, speed, spread, gravity, drag, turbulence, lifetime,
  size), ripples, multi-scale bloom, light shafts (god rays from the keyboard), lens dirt (bokeh that
  lights up in the glow), lens streaks, chromatic aberration, film grain, saturation,
  contrast, tone mapping, exposure, vignette.
- **Background**: animated nebula, aurora, retro grid with sun, paper, hyperspace warp or underwater
  light, all reacting to your playing; gradient, your own
  picture or a looping video (mp4, mov, webm, gif...; uses ffmpeg), starfield, octave guide lines.
- **Sound**: SoundFont switcher (Browse, or drop an .sf2 on the window), volume, boost, limiter,
  bass/treble, reverb (decay, wet, dry, pre-delay, low cut, damping, width), polyphony.
- **Devices**: MIDI input, MIDI output for playback, audio output, audio buffer size.
- **Video**: present mode, FPS cap, frames queued, fullscreen, menu size, graphics API.
- **Play & Record**: open/play/seek MIDI files, speed, loop, record to .mid.

## Learning mode (Learn tab)

Open a MIDI file, then pick a mode in the **Learn** tab:

- **Play along**: the notes keep falling at the speed you choose. Every note of your part is graded
  **Perfect** / **Good** / **Miss** by timing (the windows are in real milliseconds, so slowing down
  doesn't make it stricter or looser). Extra keys count as wrong notes. Accuracy, streak and speed
  sit in the top-right corner, and you get a results card at the end (Space plays again).
- **Wait for me**: the song stops at each note or chord of your part until you press all of its
  keys, and the keys you need glow softly. Good for memorizing a piece.

Extras:

- **Your part**: both hands, or only the right or left hand. The other hand plays by itself
  and its notes are faded. Hands are found from the MIDI tracks or channels (busiest two; the
  higher one is the right hand), or from a split note you set.
- Your part from the file is muted, so you hear yourself (tick "Also hear my part" to keep it).
- **Practice a section**: set A and B while playing to loop just that part. With "Speed up after
  each good pass", start slow and the speed rises a step every time you score at least the target
  (up to 100%).
- **Latency offset** if you're always graded late, and adjustable Perfect / Good windows.
- Note names on the notes and keys (Keyboard tab) pair well with it.

## Keys

| Key | Action |
| --- | --- |
| Tab or F1 | Open/close settings |
| 1-9 | Load preset from `presets/` (in number order) |
| 0 | Back to plain `config.toml` |
| Ctrl+S | Save current look as a new preset |
| F2 | Play notes with the computer keyboard (Z S X D C… and Q 2 W 3 E…; Shift = sustain, Page Up/Down = octave) |
| F8 | Clip the last stretch of your playing (instant replay) |
| C | Cycle color scheme (hands, single, velocity, rainbow, chromatic, fifths, channel) |
| N / P / G / B / H | Toggle notes / particles / ripples / bloom / light beams |
| K / L / F | Toggle keyboard / key lighting / key flares |
| T | Keyboard at top or bottom |
| Up / Down | Note speed |
| A | Built-in piano sound on/off for live playing |
| V | Cycle present mode (immediate, mailbox, vsync) |
| R | Start/stop recording to `recordings\*.mid` |
| M | Rescan MIDI devices |
| Space / Left / Right / Home / X | Play-pause / seek -5 s / +5 s / restart / stop file |
| [ / ] | Playback speed |
| F11 or Alt+Enter | Fullscreen |
| Esc | Leave fullscreen, then quit |

## Config file

The menu saves everything to `config.toml` next to the exe. You can also edit that file by hand;
saving it applies the change instantly. Presets in `presets/` only list what they change. The sections are:

- `[midi]`: which input to use, and an optional MIDI output to mirror file playback to your piano.
- `[audio]`, `[audio.reverb]`: soundfont path, volume, buffer size, reverb decay/wet/dry/damping/width.
- `[display]`: present mode, frame cap, GPU backend, fullscreen.
- `[layout]`: keyboard size and position, key range, octave guide lines.
- `[notes]`: speed, roundness, glow, brightness, attack flash, fade, sustain-pedal extension, rim light.
- `[colors]`: scheme, per-hand colors and split point, velocity gradient, saturation, hue, channel palette.
- `[keys]`: key lighting, key colors, flares, edge line.
- `[particles]`: burst size, emit rate, speed, spread, gravity (negative floats away), drag, turbulence,
  lifetime, size, brightness.
- `[ripples]`, `[background]` (gradient + starfield), `[bloom]`, `[post]` (tonemap, exposure, vignette),
  `[playback]`, `[recording]`.

### Sound

By default it loads SeeMusic's grand piano:
`C:\Program Files\SeeMusic\SeeMusic_Data\StreamingAssets\sample soundfonts\grand piano.sf2`
(232 MB, loads in a couple of seconds in the background). Point `audio.soundfont` at any `.sf2` to change it.
If your digital piano makes its own sound, press **A** or set `play_live_input = false`.

Audio uses WASAPI with a 128-frame buffer (~2.7 ms at 48 kHz). If you hear crackles, raise the
buffer in Settings > Devices. Output goes through a +3.2 dB boost and a smooth peak limiter. The sound defaults (reverb level and length,
treble, dynamics curve, stereo width, release length) were fitted against recordings of SeeMusic with the same soundfont, most recently SeeMusic playing a whole MIDI file note for note:
our engine re-played the same notes offline and the settings were swept until note decay, release
tails and the spectrum matched. Settings > Sound > "Reset sound to SeeMusic match" restores them. "Tutorial-video sound" gives the
same piano mixed like popular YouTube piano videos (measured on 7 of them, 3M to 156M views): a narrower
stereo image with centered bass (mono below 250 Hz) and about 5 dB louder. Their tone, attack brightness
and note decay were already within the range of ours.

The synth is rustysynth, vendored in `vendor/rustysynth` with piano-specific changes:
4-point cubic sample interpolation (cleaner pitch-shifted samples than linear), a short fade on the
old voice when a ringing key is struck again under the pedal (so repeated notes don't pile up and
get muddy), and an adjustable velocity curve. **Dynamics** (Sound > Touch) sets how much quieter soft
notes are: 1.0 matches SeeMusic, so soft and medium playing stays full and uses the warmer samples;
2.0 is the SoundFont standard, which needs harder playing and lands on the brighter, harsher layers.

## Why it's fast

- **No browser or game engine**: a single native exe. MIDI is read with WinMM on its own thread.
- **Audio never waits on graphics**: the MIDI callback sends each note straight to the audio thread.
- **Input is read as late as possible**: each frame first acquires the swapchain image (where vsync
  would block), *then* reads MIDI, then draws and presents, so nothing waits in a queue.
- **Mailbox present + 1 frame in flight** by default: no vsync queue and no tearing. It renders at
  hundreds of FPS and always shows the newest frame, so your note is on screen within about one
  monitor refresh. Set `max_fps` (e.g. 360) if you'd rather spare the GPU.
- Everything is drawn by one instanced shader, a mip-chain bloom and (if on) a quarter-resolution
  smoke simulation. All effects run on the GPU; the CPU only uploads a few hundred small structs per
  frame, so turning effects on doesn't delay when your note is read. On a weak GPU, set smoke detail
  to Fast and lower bloom Size if the FPS counter drops below your monitor's refresh rate.
- Note textures are computed per pixel inside the note only (no texture files), light shafts are a
  28-tap march at quarter resolution, and lens dirt is one texture read, so the newest effects add a
  fraction of a millisecond of GPU time and nothing to input latency.

Every preset uses the same flat studio keyboard (no felt strip): pressed keys fill with a glowing
gradient in the preset's colors, bright at the back where the note lands and deeper toward the front.

| # | Preset | Look |
|---|---|---|
| 1 | Violet embers | Periwinkle bars with crisp white edges and a violet glow that turn lavender as they fall; white flares and curling embers on every hit. |
| 2 | Rainbow galaxy | Notes from blue through violet to pink and peach, in a purple galaxy full of stars, with motes drifting up. |
| 3 | Aurora glass | Clear glass notes in violet and mint under a faint aurora. |
| 4 | Gem galaxy | Sapphire and amethyst gem notes that flash a star glint when they land, over a blue nebula. |
| 5 | Crystal cathedral | Bevelled crystal notes with god rays streaming up from every key that plays. |
| 6 | Frozen | Frosted ice-glass notes, a pale shimmer overhead and twinkling frost glints. |
| 7 | Stardust | Soft pastel blue, lilac and pink pills filled with twinkling stardust, on a plum night sky. |
| 8 | Fire | Hollow golden outlines, lots of fire embers floating up and warm smoke over a low orange glow. |
| 9 | Ripples | Teal-to-violet notes on deep teal. Each key sends out a thin ring of light. |
| 10 | Arcade | Chunky retro pixels, square sunset-colored notes with bright outlines, pixel bits and a starfield. |
| 11 | Midnight cover | Soft sky-blue and lilac notes with a gentle glow on deep navy, a few fine sparks. |
| 12 | Particle storm | Glowing blue-to-magenta notes that burst into rising, swirling particles and smoke. |
| 13 | Rose embers | Hot pink bars warming to peach with a crimson glow; gold-to-rose embers curl up from each hit. |
| 14 | Tide glow | Cobalt bars brightening to aqua with rippling water light and an electric blue glow. |
| 15 | Starlight | Violet bars turning pink, filled with stardust, with sparkles bursting up over a faint nebula. |

Press 1 to 9 or pick one in the Presets tab. Built-in presets you haven't edited are updated
automatically when you install a new version, and retired ones you never edited are removed.

## Build from source

Install Rust from https://rustup.rs, then in this folder:

```
cargo run --release -- --demo
```

Linux needs `libasound2-dev`. To cross-build the Windows exe from Linux:
`rustup target add x86_64-pc-windows-gnu`, install `mingw-w64`, then
`cargo build --release --target x86_64-pc-windows-gnu`.

## Layout

```
src/main.rs       app loop, frame ordering, hotkeys, demo mode
src/midi.rs       MIDI input thread (hot-plug), playback output
src/audio.rs      WASAPI output, rustysynth SF2 synth, reverb
src/scene.rs      note/key/particle/ripple state, colors, draw list building
src/song.rs       .mid loading, playback, recording
src/settings.rs   config + presets + hot reload + migration
src/ui.rs         settings menu (egui)
src/log.rs        log file + in-app log
src/gfx/          wgpu renderer, quad.wgsl (all shapes), post.wgsl (bloom, streaks, grade),
                  fluid.rs + fluid.wgsl (smoke simulation)
```

See CREDITS.md for the soundfont credit (CC-BY 3.0).
