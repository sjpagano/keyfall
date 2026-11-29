# Credits

## Piano sound
The piano sound offered for download ("Grand-Piano.sf2") is the Yamaha C5 Grand SoundFont (v2.4).
It is based on the Salamander Grand Piano samples by Alexander Holm, with the SoundFont conversion by
John Nebauer, licensed under Creative Commons Attribution 3.0 (CC-BY 3.0):
https://creativecommons.org/licenses/by/3.0/

It is downloaded separately (it is not part of the program) and is used unmodified.

## Libraries
wgpu, winit, midir, midly, cpal, rustysynth (vendored and modified, MIT, see vendor/rustysynth/LICENSE), serde, toml, bytemuck, pollster, egui, image, serde_json (MIT / Apache-2.0). Downloads use the curl and tar that come with Windows 10 and 11.

Note-name labels use glyphs from the Inter typeface (SIL Open Font License 1.1, by Rasmus Andersson)
and the sharp and flat signs from DejaVu Sans (Bitstream Vera / DejaVu license). The treble and bass
clefs on the sheet-music staff come from GNU FreeSerif (GPL with the font exception). They are baked into
src/gfx/glyphs.r8 by tools/gen_glyphs.py.
