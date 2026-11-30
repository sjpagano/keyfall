# Writes the built-in free songs (public domain melodies, our own easy arrangements) as both
# MIDI (assets/songs/*.mid) and MusicXML with fingering (assets/songs/*.musicxml).
# Durations are in 16ths (4 = quarter). A note is "C4:4:1" = pitch : length : finger;
# "r:4" is a rest; chords join pitches with "+" and fingers with "+": "C3+G3:16:5+1".
import os, struct, sys

OUT = sys.argv[1] if len(sys.argv) > 1 else 'assets/songs'

SONGS = [
 dict(file='1-twinkle-twinkle', title='Twinkle, Twinkle, Little Star', composer='Traditional', beats=4, beat_type=4, fifths=0, tempo=100,
  rh="""C4:4:1 C4:4:1 G4:4:4 G4:4:4 | A4:4:5 A4:4:5 G4:8:4 | F4:4:4 F4:4:4 E4:4:3 E4:4:3 | D4:4:2 D4:4:2 C4:8:1 |
        G4:4:5 G4:4:5 F4:4:4 F4:4:4 | E4:4:3 E4:4:3 D4:8:2 | G4:4:5 G4:4:5 F4:4:4 F4:4:4 | E4:4:3 E4:4:3 D4:8:2 |
        C4:4:1 C4:4:1 G4:4:4 G4:4:4 | A4:4:5 A4:4:5 G4:8:4 | F4:4:4 F4:4:4 E4:4:3 E4:4:3 | D4:4:2 D4:4:2 C4:8:1""",
  lh="""C3:16:5 | F3:8:2 C3:8:5 | F3:8:2 C3:8:5 | G3:8:1 C3:8:5 |
        C3:8:5 F3:8:2 | C3:8:5 G3:8:1 | C3:8:5 F3:8:2 | C3:8:5 G3:8:1 |
        C3:16:5 | F3:8:2 C3:8:5 | F3:8:2 C3:8:5 | G3:8:1 C3:8:5"""),
 dict(file='2-ode-to-joy', title='Ode to Joy', composer='Ludwig van Beethoven', beats=4, beat_type=4, fifths=0, tempo=108,
  rh="""E4:4:3 E4:4:3 F4:4:4 G4:4:5 | G4:4:5 F4:4:4 E4:4:3 D4:4:2 | C4:4:1 C4:4:1 D4:4:2 E4:4:3 | E4:6:3 D4:2:2 D4:8:2 |
        E4:4:3 E4:4:3 F4:4:4 G4:4:5 | G4:4:5 F4:4:4 E4:4:3 D4:4:2 | C4:4:1 C4:4:1 D4:4:2 E4:4:3 | D4:6:2 C4:2:1 C4:8:1 |
        D4:4:2 D4:4:2 E4:4:3 C4:4:1 | D4:4:2 E4:2:3 F4:2:4 E4:4:3 C4:4:1 | D4:4:2 E4:2:3 F4:2:4 E4:4:3 D4:4:2 | C4:4:1 D4:4:2 G3:8:1 |
        E4:4:3 E4:4:3 F4:4:4 G4:4:5 | G4:4:5 F4:4:4 E4:4:3 D4:4:2 | C4:4:1 C4:4:1 D4:4:2 E4:4:3 | D4:6:2 C4:2:1 C4:8:1""",
  lh="""C3:16:5 | G3:16:1 | C3:16:5 | G3:16:1 |
        C3:16:5 | G3:16:1 | C3:16:5 | G3:8:1 C3:8:5 |
        G3:16:1 | C3:16:5 | G3:16:1 | C3:8:5 r:8 |
        C3:16:5 | G3:16:1 | C3:16:5 | G3:8:1 C3:8:5"""),
 dict(file='3-happy-birthday', title='Happy Birthday', composer='Mildred and Patty Hill', beats=3, beat_type=4, fifths=0, tempo=100,
  pickup=4,
  rh="""G4:2:1 G4:2:1 | A4:4:2 G4:4:1 C5:4:4 | B4:8:3 G4:2:1 G4:2:1 | A4:4:2 G4:4:1 D5:4:5 | C5:8:4 G4:2:1 G4:2:1 |
        G5:4:5 E5:4:3 C5:4:1 | B4:4:3 A4:4:2 F5:2:4 F5:2:4 | E5:4:3 C5:4:1 D5:4:2 | C5:12:1""",
  lh="""r:4 | C3:12:5 | G3:12:1 | G3:12:1 | C3:12:5 |
        C3:12:5 | F3:12:2 | C3:8:5 G3:4:1 | C3:12:5"""),
 dict(file='4-jingle-bells', title='Jingle Bells', composer='James Lord Pierpont', beats=4, beat_type=4, fifths=0, tempo=120,
  rh="""E4:4:3 E4:4:3 E4:8:3 | E4:4:3 E4:4:3 E4:8:3 | E4:4:3 G4:4:5 C4:4:1 D4:4:2 | E4:16:3 |
        F4:4:4 F4:4:4 F4:4:4 F4:4:4 | F4:4:4 E4:4:3 E4:4:3 E4:2:3 E4:2:3 | E4:4:3 D4:4:2 D4:4:2 E4:4:3 | D4:8:2 G4:8:5 |
        E4:4:3 E4:4:3 E4:8:3 | E4:4:3 E4:4:3 E4:8:3 | E4:4:3 G4:4:5 C4:4:1 D4:4:2 | E4:16:3 |
        F4:4:4 F4:4:4 F4:4:4 F4:4:4 | F4:4:4 E4:4:3 E4:4:3 E4:2:3 E4:2:3 | G4:4:5 G4:4:5 F4:4:4 D4:4:2 | C4:16:1""",
  lh="""C3:16:5 | C3:16:5 | C3:16:5 | C3:16:5 |
        F3:16:2 | C3:16:5 | D3:16:4 | G3:16:1 |
        C3:16:5 | C3:16:5 | C3:16:5 | C3:16:5 |
        F3:16:2 | C3:16:5 | G3:16:1 | C3:16:5"""),
 dict(file='5-fur-elise', title='Für Elise (opening)', composer='Ludwig van Beethoven', beats=3, beat_type=8, fifths=0, tempo=66,
  pickup=2,
  rh="""E5:1:5 D#5:1:4 |
        E5:1:5 D#5:1:4 E5:1:5 B4:1:2 D5:1:4 C5:1:3 | A4:2:1 r:1 C4:1:1 E4:1:2 A4:1:4 | B4:2:5 r:1 E4:1:1 G#4:1:3 B4:1:4 | C5:2:5 r:1 E4:1:1 E5:1:5 D#5:1:4 |
        E5:1:5 D#5:1:4 E5:1:5 B4:1:2 D5:1:4 C5:1:3 | A4:2:1 r:1 C4:1:1 E4:1:2 A4:1:4 | B4:2:5 r:1 E4:1:1 C5:1:4 B4:1:3 | A4:4:2 E5:1:5 D#5:1:4 |
        E5:1:5 D#5:1:4 E5:1:5 B4:1:2 D5:1:4 C5:1:3 | A4:2:1 r:1 C4:1:1 E4:1:2 A4:1:4 | B4:2:5 r:1 E4:1:1 G#4:1:3 B4:1:4 | C5:2:5 r:1 E4:1:1 E5:1:5 D#5:1:4 |
        E5:1:5 D#5:1:4 E5:1:5 B4:1:2 D5:1:4 C5:1:3 | A4:2:1 r:1 C4:1:1 E4:1:2 A4:1:4 | B4:2:5 r:1 E4:1:1 C5:1:4 B4:1:3 | A4:6:2""",
  lh="""r:2 |
        r:6 | A2:1:5 E3:1:2 A3:1:1 r:3 | E2:1:5 E3:1:2 G#3:1:1 r:3 | A2:1:5 E3:1:2 A3:1:1 r:3 |
        r:6 | A2:1:5 E3:1:2 A3:1:1 r:3 | E2:1:5 E3:1:2 G#3:1:1 r:3 | A2:1:5 E3:1:2 A3:1:1 r:3 |
        r:6 | A2:1:5 E3:1:2 A3:1:1 r:3 | E2:1:5 E3:1:2 G#3:1:1 r:3 | A2:1:5 E3:1:2 A3:1:1 r:3 |
        r:6 | A2:1:5 E3:1:2 A3:1:1 r:3 | E2:1:5 E3:1:2 G#3:1:1 r:3 | A2:1:5 E3:1:2 A3:1:1 r:3"""),
]

STEP = {'C': 0, 'D': 2, 'E': 4, 'F': 5, 'G': 7, 'A': 9, 'B': 11}

def parse_pitch(p):
    step, rest = p[0], p[1:]
    alter = rest.count('#') - rest.count('b')
    octave = int(rest.replace('#', '').replace('b', ''))
    return step, alter, octave, 12 * (octave + 1) + STEP[step] + alter

def parse_voice(text):
    bars = []
    for bar in text.split('|'):
        evs = []
        for tok in bar.split():
            parts = tok.split(':')
            if parts[0] == 'r':
                evs.append((None, int(parts[1]), None))
            else:
                ps = parts[0].split('+')
                fs = parts[2].split('+') if len(parts) > 2 else [''] * len(ps)
                evs.append((ps, int(parts[1]), fs))
        bars.append(evs)
    return bars

def bar_len(song, i):
    full = song['beats'] * 16 // song['beat_type']
    return song['pickup'] if (i == 0 and song.get('pickup')) else full

def check(song, voice, bars):
    for i, b in enumerate(bars):
        n = sum(e[1] for e in b)
        if n != bar_len(song, i):
            raise SystemExit(f"{song['file']} {voice} bar {i + 1}: {n} sixteenths, expected {bar_len(song, i)}")

# ---------- MIDI
def vlq(n):
    out = [n & 0x7f]
    n >>= 7
    while n:
        out.insert(0, (n & 0x7f) | 0x80)
        n >>= 7
    return bytes(out)

def track(events):
    events.sort(key=lambda e: (e[0], e[1]))
    data, t = b'', 0
    for at, _, msg in events:
        data += vlq(at - t) + msg
        t = at
    data += vlq(0) + b'\xff\x2f\x00'
    return b'MTrk' + struct.pack('>I', len(data)) + data

def write_midi(song, rh, lh, path):
    tpq = 480
    t16 = tpq // 4
    full = song['beats'] * 16 // song['beat_type']
    pad = full - song['pickup'] if song.get('pickup') else 0  # pickup bars start partway into bar 1
    def notes(bars, ch, vel):
        ev, t = [], pad
        for b in bars:
            for ps, d, _ in b:
                if ps:
                    for p in ps:
                        n = parse_pitch(p)[3]
                        ev.append((t * t16, 1, bytes([0x90 | ch, n, vel])))
                        ev.append(((t + d) * t16 - 8, 0, bytes([0x80 | ch, n, 0])))
                t += d
        return ev
    us = int(60_000_000 / song['tempo'] * (4 / 4))
    den = {2: 1, 4: 2, 8: 3}[song['beat_type']]
    meta = [(0, 0, b'\xff\x51\x03' + us.to_bytes(3, 'big')),
            (0, 0, bytes([0xff, 0x58, 4, song['beats'], den, 24, 8])),
            (0, 0, bytes([0xff, 0x59, 2, song['fifths'] & 0xff, 0])),
            (0, 0, b'\xff\x03' + vlq(len(song['title'].encode())) + song['title'].encode())]
    def named(name, ev):
        return [(0, 0, b'\xff\x03' + vlq(len(name)) + name.encode())] + ev
    trs = [track(meta), track(named('Right hand', notes(rh, 0, 84))), track(named('Left hand', notes(lh, 1, 66)))]
    with open(path, 'wb') as f:
        f.write(b'MThd' + struct.pack('>IHHH', 6, 1, len(trs), tpq) + b''.join(trs))

# ---------- MusicXML
TYPES = {16: ('whole', 0), 12: ('half', 1), 8: ('half', 0), 6: ('quarter', 1), 4: ('quarter', 0), 3: ('eighth', 1), 2: ('eighth', 0), 1: ('16th', 0)}

def xml_escape(s):
    return s.replace('&', '&amp;').replace('<', '&lt;').replace('>', '&gt;')

def write_xml(song, rh, lh, path):
    out = ['<?xml version="1.0" encoding="UTF-8"?>',
           '<!DOCTYPE score-partwise PUBLIC "-//Recordare//DTD MusicXML 4.0 Partwise//EN" "http://www.musicxml.org/dtds/partwise.dtd">',
           '<score-partwise version="4.0">',
           f'<work><work-title>{xml_escape(song["title"])}</work-title></work>',
           f'<identification><creator type="composer">{xml_escape(song["composer"])}</creator></identification>',
           '<part-list><score-part id="P1"><part-name>Piano</part-name></score-part></part-list>',
           '<part id="P1">']
    def notes_xml(evs, staff, voice):
        x = []
        for ps, d, fs in evs:
            typ, dots = TYPES[d]
            if ps is None:
                x.append(f'<note><rest/><duration>{d}</duration><voice>{voice}</voice><type>{typ}</type>{"<dot/>" * dots}<staff>{staff}</staff></note>')
                continue
            for k, p in enumerate(ps):
                step, alter, octv, _ = parse_pitch(p)
                alt = f'<alter>{alter}</alter>' if alter else ''
                acc = {1: '<accidental>sharp</accidental>', -1: '<accidental>flat</accidental>'}.get(alter, '')
                stem = 'up' if staff == 1 else 'down'
                fing = f'<notations><technical><fingering>{fs[k]}</fingering></technical></notations>' if fs and k < len(fs) and fs[k] else ''
                chord = '<chord/>' if k > 0 else ''
                x.append(f'<note>{chord}<pitch><step>{step}</step>{alt}<octave>{octv}</octave></pitch><duration>{d}</duration>'
                         f'<voice>{voice}</voice><type>{typ}</type>{"<dot/>" * dots}{acc}<stem>{stem}</stem><staff>{staff}</staff>{fing}</note>')
        return x
    for i in range(len(rh)):
        out.append(f'<measure number="{i if song.get("pickup") else i + 1}"' + (' implicit="yes"' if i == 0 and song.get('pickup') else '') + '>')
        if i == 0:
            out.append(f'<attributes><divisions>4</divisions><key><fifths>{song["fifths"]}</fifths></key>'
                       f'<time><beats>{song["beats"]}</beats><beat-type>{song["beat_type"]}</beat-type></time><staves>2</staves>'
                       '<clef number="1"><sign>G</sign><line>2</line></clef><clef number="2"><sign>F</sign><line>4</line></clef></attributes>')
            out.append(f'<direction placement="above"><direction-type><metronome><beat-unit>quarter</beat-unit><per-minute>{song["tempo"]}</per-minute></metronome></direction-type><sound tempo="{song["tempo"]}"/></direction>')
        out += notes_xml(rh[i], 1, 1)
        out.append(f'<backup><duration>{bar_len(song, i)}</duration></backup>')
        out += notes_xml(lh[i], 2, 5)
        if i == len(rh) - 1:
            out.append('<barline location="right"><bar-style>light-heavy</bar-style></barline>')
        out.append('</measure>')
    out += ['</part>', '</score-partwise>']
    with open(path, 'w', encoding='utf-8') as f:
        f.write('\n'.join(out) + '\n')

os.makedirs(OUT, exist_ok=True)
for song in SONGS:
    rh, lh = parse_voice(song['rh']), parse_voice(song['lh'])
    assert len(rh) == len(lh), song['file']
    check(song, 'rh', rh)
    check(song, 'lh', lh)
    write_midi(song, rh, lh, os.path.join(OUT, song['file'] + '.mid'))
    write_xml(song, rh, lh, os.path.join(OUT, song['file'] + '.musicxml'))
    print('wrote', song['file'])
