<p align="center"><img src="assets/icon.png" width="128" alt="Keyfall icon"></p>

<h1 align="center">Keyfall</h1>

<p align="center">A glowing, low-latency piano visualizer for Windows, with a built-in concert grand.</p>

Play your MIDI keyboard and watch every note fall, glow and burst into light as you play it, or drop
in a MIDI or MusicXML file and learn it with falling notes, printed sheet music, finger numbers and scoring. Keyfall is a small native
app (no browser, no game engine), so what you play shows up and sounds right away.

![Keyfall](docs/screenshot.png)

## Install

1. Download **Keyfall-setup.exe** from the [latest release](https://github.com/sjpagano/keyfall/releases/latest)
   and run it. It installs just for you (no administrator prompt) and adds Keyfall to the Start menu.
2. Windows may say "Windows protected your PC", because the app isn't code-signed. Click **More info**,
   then **Run anyway**.
3. The welcome screen offers to download the piano sound (about 240 MB, once). You can also use any
   `.sf2` SoundFont you already have.

Prefer no installer? Download **Keyfall-windows.zip** instead, unzip it anywhere and run **Keyfall.exe**.

Keyfall updates itself: when a new version is out, an **Update** button appears in the top-right
corner. One click downloads it and restarts the app. Your settings, your own looks, recordings and
clips are kept.

## Getting started

- **Plug in a MIDI keyboard** (USB, or Bluetooth after pairing it in Windows settings) and start playing. It's found automatically, and you can plug it in
  while the app is open. Close other apps that use the keyboard (a DAW, another visualizer) first:
  Windows lets only one app open a MIDI device at a time.
- **No keyboard?** Your computer keyboard plays notes: the bottom row `Z S X D C V G B...` and the top
  row `Q 2 W 3 E R 5 T...`, like piano keys. Shift is the sustain pedal and Page Up / Page Down change
  the octave. Press **F2** to turn this on or off.
- **Open the menu** with **Tab** or the Menu button in the top-right corner.
- **Pick a look** under Looks. Every part of a look (notes, colors, keyboard, effects, background) can
  be changed, and you can save your own.
- **Play a song**: pick one in Menu > Songs (a few free songs are included), or drag a MIDI (`.mid`)
  or MusicXML (`.musicxml`, `.mxl`) file onto the window. Put your own songs in the `songs` folder, or
  add the folder you keep them in. MusicXML is what notation apps such as MuseScore export.
  A song pack (a `.zip` of songs) can be added from Menu > Songs or dropped on the window; it gets its
  own section in the library.
- **Learn a song**: press Learn next to it in Menu > Songs, or pick it from the list in Menu > Learn.
  Clicking a song in Songs just plays it to listen to. Each song remembers its own speed, practice
  loop, hand and transpose. Star songs to keep them under Favorites.
- **Read the music**: Menu > Learn > Sheet music shows the song as a printed page with a cursor.

## What it can do

- **15 built-in looks** with glowing notes, flares, embers, sparks, smoke, ripples, light beams and
  animated backgrounds, all running on the GPU. Pressed keys light up with the note colors.
- **Learn mode**: *Play along* grades every note Perfect, Good or Miss and gives you a score at the end.
  *Wait for me* pauses at each note until you play it. Practice only one hand, loop a section and speed up
  as you improve.
- **Sheet music**: the song as a printed page (treble and bass staff, a few lines at a time, turning as
  it plays), or a scrolling staff above the falling notes. MusicXML files show exactly as written;
  for MIDI files Keyfall works out the rhythm, bars, clefs and accidentals.
- **Finger numbers** on the sheet music and the falling notes: from the file when it has them,
  otherwise Keyfall works out a comfortable fingering for each hand.
- **Note names** on the falling notes and the keys, chord names, and a sustain pedal light.
- **Instant replay**: press **F8** to save the last stretch of what you played as a clip, then trim
  it, play it back, practice it or export it.
- **Record** your playing to a MIDI file, and **export videos** (MP4) of any song with the current
  look and sound.
- **Backgrounds**: animated scenes, gradients, your own picture or a looping video.
- **Built-in piano** with reverb, tone controls and a limiter, or turn it off if your digital
  piano makes its own sound.

## Keys

| Key | What it does |
| --- | --- |
| Tab or F1 | Open or close the menu |
| ? | Show every keyboard shortcut |
| F11 or Alt+Enter | Fullscreen (Esc leaves fullscreen) |
| F8 | Save the last stretch of your playing as a clip |
| Space | Play or pause the song |
| Left / Right / Home | Back 5 s / forward 5 s / start of the song |
| Up / Down | Faster or slower falling notes |
| F2 | Computer keyboard plays notes on or off |
| Letter and number keys | Play notes (while the computer keyboard is on) |

## Troubleshooting

- **No sound**: open Menu > Sound and check that a piano sound is chosen, or click *Download piano
  sound*. If your digital piano makes its own sound, untick *Play my keyboard through it*.
- **Keyboard not found**: close other music apps, unplug and replug it, then look in Menu > Sound > Devices.
- **Crackling sound**: raise the audio buffer in Menu > Sound > Devices.
- **Something else**: Menu > Settings > About has a log; `keyfall.log` in the app folder has the same thing.
  Please [open an issue](https://github.com/sjpagano/keyfall/issues) with it.

## The looks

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

Built-in looks you haven't edited update themselves with new versions.

## Settings file

Everything is saved to `config.toml` in the app folder as you change it. You can edit it by hand too,
and saving the file applies the change right away. Your own looks are `.toml` files in `presets/`.

## For developers

### Why it's fast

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

### Build from source

Install Rust from https://rustup.rs, then in this folder:

```
cargo run --release -- --demo
```

Linux needs `libasound2-dev`. To cross-build the Windows exe from Linux:
`rustup target add x86_64-pc-windows-gnu`, install `mingw-w64`, then
`cargo build --release --target x86_64-pc-windows-gnu`.

Handy flags: `--demo` plays by itself, `--preset N` starts with a look, `--menu --tab Looks` opens the
menu on a tab.

### Layout

```
src/main.rs       app loop, frame ordering, keys, demo mode
src/midi.rs       MIDI input thread (hot-plug), playback output
src/audio.rs      WASAPI output, rustysynth SF2 synth, reverb
src/scene.rs      note/key/particle/ripple state, colors, draw list building
src/song.rs       .mid loading, playback, recording
src/learn.rs      learn mode scoring and wait mode
src/settings.rs   config, presets, hot reload, migration
src/updater.rs    self-update from GitHub releases, piano sound download
src/ui.rs         menu (egui)
src/gfx/          wgpu renderer, quad.wgsl (all shapes), post.wgsl (bloom, streaks, grade),
                  fluid.rs + fluid.wgsl (smoke simulation)
```

## License

Keyfall is MIT licensed (see [LICENSE](LICENSE)). The piano sound and fonts have their own licenses,
listed in [CREDITS.md](CREDITS.md).
