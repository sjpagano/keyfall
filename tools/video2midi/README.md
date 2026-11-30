# video2midi

Turns a falling-notes piano tutorial video (Synthesia, SeeMusic and similar styles) into a MIDI file
you can drop onto Keyfall.

## Use it
1. Double-click `video2midi.bat`, paste a YouTube link, press Enter.
   Or drag a video file you already have onto `video2midi.bat`.
2. The first run installs what it needs automatically (a minute or two, about 150 MB).
   A 4-minute video takes about a minute to read.
3. You get:
   - `Song Title.mid` in this folder (for a link) or next to your video (for a file).
     Left and right hand go on separate tracks when the video colours them differently.
   - `Song Title_check.jpg`: twelve moments from the video with the notes it heard drawn as
     small squares under the keyboard. If the squares sit under the lit keys, the MIDI is right.
   Downloaded videos are kept in the `downloads` folder. Delete them whenever you like.

## How it works
It finds the keyboard, uses the pattern of black keys (groups of 2 and 3) to name every key, then
watches every key in every frame. A key that changes colour is a note being played. It also watches
the falling notes just above the keyboard. That filters out glow spilling onto neighbouring keys and
splits repeated notes of the same key, even when the key never goes dark between them.

## Options (from a command prompt)
    video2midi.bat "https://youtu.be/..." --start 0:15 --end 3:40   only read part of the video
    video2midi.bat song.mp4 --lowest-key C2       if the notes come out an octave off, name the leftmost key
    video2midi.bat song.mp4 --sensitivity 1.5     notes missed? raise it. Extra notes? lower it (0.7)
    video2midi.bat song.mp4 --mode notes        read only the falling notes (or --mode keys: only the lit keys)
    video2midi.bat song.mp4 --one-track           don't split the hands
    video2midi.bat song.mp4 --keep-start          keep the video's timing (default: first note at 0.5 s)
    video2midi.bat song.mp4 --debug               also save _keys.png showing where each key is read

## Limits
- The whole keyboard should be visible and not move. Full 88-key keyboards are named automatically.
  For smaller keyboards it guesses the octave from the middle, so check it and use `--lowest-key` if needed.
- It needs either keys that light up or falling notes that land on the keyboard top (it picks per video).
  Videos with the pianist's real hands over the keys work, but expect some missed or extra notes.
- Hands are split by note colour. When both hands use the same colours you get one track.
- Volume (velocity) isn't in the video, so every note gets the same velocity.
- Timing is to the nearest video frame (1/30 s for most YouTube videos). It's not snapped to a beat grid.
- Cuts to a different camera, or a pianist's hands covering the keys, can drop or add a few notes.
