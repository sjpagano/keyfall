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

No keyboard handy? Run `piano-viz.exe --demo` (or `--demo --preset 3`) to watch it play itself.
Drag any `.mid` file onto the window to play it with falling notes, or run `piano-viz.exe song.mid`.

The window title shows what's connected, the FPS, and **note->GPU** latency: the time from the MIDI
message arriving to the frame being handed to the GPU, which is typically well under 1 ms.

## Settings menu (Tab)

Everything is adjustable live from the menu, and changes save automatically:

- **Presets**: one-click looks; save your own.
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
  picture, starfield, octave guide lines.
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

Every preset has one signature effect and keeps the rest calm, in the style of the clean, glowing
piano videos on YouTube: soft glow, fine particles, quiet backgrounds, no film grain or lens clutter.

| # | Preset | Look |
|---|---|---|
| 1 | Classic | Clean two-hand bars with a soft glow and small sparks at the keys. |
| 2 | Neon | Neon tubes in magenta and cyan on deep violet, with light beams shining up from pressed keys. |
| 3 | Fireworks | Warm white notes that set off gold, peach and rose spark fireworks on every hit, under a few stars. |
| 4 | Ripples | Teal-to-violet notes on deep teal. Each key sends out a thin ring of light. |
| 5 | Rainbow galaxy | Notes from blue through violet to pink and peach, in a purple galaxy full of stars, with motes drifting up. |
| 6 | Minimal | Flat pastel notes on charcoal, no glow or particles. Elegant and the lightest on the GPU. |
| 7 | Cinematic smoke | Movie-poster look: warm amber and coral notes with thick colored smoke rolling up from the keys. |
| 8 | Aurora glass | Clear glass notes in violet and mint under a faint aurora. |
| 9 | Fire | Hollow golden outlines, lots of fire embers floating up and warm smoke over a low orange glow. |
| 10 | Gem galaxy | Sapphire and amethyst gem notes that flash a star glint when they land, over a blue nebula. |
| 11 | Crystal cathedral | Bevelled crystal notes with god rays streaming up from every key that plays. |
| 12 | Molten core | Notes of flowing molten lava, red in the left hand and gold in the right, with embers. |
| 13 | Frozen | Frosted ice-glass notes, icy keys, a pale shimmer overhead and twinkling frost glints. |
| 14 | Stardust | Soft pastel blue, lilac and pink pills filled with twinkling stardust, on a plum night sky. |
| 15 | Synthwave | Retro synthwave: a dim neon grid and sunset behind clean pink and cyan bars. |
| 16 | Sumi ink | Ink on paper: dark rounded notes on warm paper, with ink clouds blooming from the keys. No glow. |
| 17 | Arcade | Arcade: chunky retro pixels, square sunset-colored notes with bright outlines, pixel bits and a starfield. |
| 18 | Hyperspace | Hyperspace: glowing comet notes racing through a calm starfield that streaks faintly when you play hard. |
| 19 | Deep sea | Deep sea: soft bubble notes in teal and blue, gentle underwater light and a few rising bubbles. |
| 20 | Noir | Black and warm white only, soft smoke and a gentle vignette. |
| 21 | Confetti day | Daytime: a bright pastel sky, glossy candy notes in blue, lilac and pink, and matching confetti. |
| 22 | Glitch | Cyber: hollow pink and violet notes with pixel bursts; the picture flickers on loud hits. |
| 23 | Lesson | Piano-lesson look: flat green and blue blocks with light edges on dark grey, like a learning app tutorial. |
| 24 | Midnight cover | Night-sky piano cover: soft sky-blue and lilac notes with a gentle glow on deep navy, a few fine sparks. |
| 25 | Particle storm | Cinematic particle storm: glowing blue-to-magenta notes that burst into rising, swirling particles and smoke. |
| 26 | Black midi | Black-MIDI look: thin flat notes in a smooth blue-to-orange spectrum on pure black, built for very dense songs. |
| 27 | Led rig | LED-strip piano rig: thin bright light bars in amber, coral and rose, light beams and a glowing strip above the keys. |
| 28 | Lofi dusk | Lo-fi dusk: soft white and peach notes under a purple-pink evening sky, with slow drifting sparkles. |

Presets 23 to 28 recreate the general styles of well-known kinds of visualizer videos (lesson apps,
night-sky covers, particle storms, black MIDI, LED-strip pianos, lo-fi). Press 1 to 9 or pick one in the Presets tab. Built-in presets you haven't edited are updated
automatically when you install a new version.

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
