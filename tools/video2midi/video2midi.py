# /// script
# requires-python = ">=3.10,<3.14"
# dependencies = [
#   "opencv-python-headless>=4.8",
#   "numpy>=1.24",
#   "mido>=1.3",
#   "yt-dlp[default]",
#   "deno",
# ]
# ///
"""video2midi: falling-notes piano tutorial video (Synthesia / SeeMusic style) -> MIDI.

It finds the piano keyboard in the video, works out which key is which, then watches every
key frame by frame. A key that lights up (changes colour) is a note being played. Notes are
split into left/right hand tracks by their colour.

Usage:
  video2midi.py "https://www.youtube.com/watch?v=..."     # downloads the video first
  video2midi.py tutorial.mp4                              # a video file you already have
  options: --out song.mid  --start 0:05  --end 3:20  --lowest-key A0  --sensitivity 1.0
           --one-track  --keep-start  --debug
"""
from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path

import cv2
import mido
import numpy as np

BLACK_PCS = {1, 3, 6, 8, 10}
NOTE_NAMES = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"]


def is_black(n: int) -> bool:
    return n % 12 in BLACK_PCS


def note_name(n: int) -> str:
    return f"{NOTE_NAMES[n % 12]}{n // 12 - 1}"


def parse_note(s: str) -> int:
    m = re.fullmatch(r"([A-Ga-g])([#b]?)(-?\d)", s.strip())
    if not m:
        raise argparse.ArgumentTypeError(f"not a note name: {s} (try A0, C2, C4)")
    pc = {"C": 0, "D": 2, "E": 4, "F": 5, "G": 7, "A": 9, "B": 11}[m.group(1).upper()]
    pc += {"#": 1, "b": -1, "": 0}[m.group(2)]
    return pc + 12 * (int(m.group(3)) + 1)


def parse_time(s: str) -> float:
    parts = [float(p) for p in s.split(":")]
    t = 0.0
    for p in parts:
        t = t * 60 + p
    return t


def log(*a):
    print(*a, flush=True)


# ---------------------------------------------------------------- download

def download(url: str, folder: Path) -> Path:
    import os
    import yt_dlp

    # YouTube needs a JavaScript runtime; the "deno" package puts one next to this Python
    os.environ["PATH"] = str(Path(sys.executable).parent) + os.pathsep + os.environ.get("PATH", "")

    folder.mkdir(parents=True, exist_ok=True)
    opts = {
        # video only (no audio needed), H.264 so OpenCV can read it, 720p is plenty
        "format": "bv*[vcodec^=avc1][height<=720]/bv*[height<=720][ext=mp4]/b[height<=720]/bv*/b",
        "outtmpl": str(folder / "%(title).80s [%(id)s].%(ext)s"),
        "quiet": True,
        "no_warnings": True,
        "noplaylist": True,
    }
    log("Downloading video...")
    try:
        with yt_dlp.YoutubeDL(opts) as ydl:
            info = ydl.extract_info(url, download=True)
            path = Path(ydl.prepare_filename(info))
    except yt_dlp.utils.DownloadError as e:
        raise SystemExit(f"Couldn't download that video:\n  {e}\n"
                         "If YouTube changed something, updating usually fixes it: delete the folder\n"
                         "%LOCALAPPDATA%\\uv\\cache and run again. Or download the video yourself and drag the file in.")
    log(f"  saved {path.name}")
    return path


# ---------------------------------------------------------------- keyboard detection

class Keyboard:
    def __init__(self):
        self.keys: list[int] = []          # midi note per key
        self.pts: list[tuple[int, int, int, int]] = []  # sample rect x0,y0,x1,y1 per key
        self.black_band = (0, 0)
        self.white_band = (0, 0)
        self.x_range = (0, 0)


def read_frames_at(cap, idxs, roi=None):
    out = []
    for i in idxs:
        cap.set(cv2.CAP_PROP_POS_FRAMES, int(i))
        ok, fr = cap.read()
        if ok:
            out.append(fr)
    return out


def runs(mask: np.ndarray):
    """(start, end) of True runs in a 1-D bool array, end exclusive."""
    d = np.diff(np.concatenate([[0], mask.astype(np.int8), [0]]))
    return list(zip(np.where(d == 1)[0], np.where(d == -1)[0]))


def find_black_band(gray: np.ndarray):
    """Rows where a row crosses lots of dark/bright key edges. Returns (y0, y1) or None."""
    H, W = gray.shape
    counts = np.zeros(H, int)
    for y in range(H // 3, H):
        row = gray[y].astype(np.float32)
        row = cv2.blur(row.reshape(1, -1), (3, 1)).ravel()
        lo, hi = np.percentile(row, 10), np.percentile(row, 90)
        if hi - lo < 60:
            continue
        thr = (lo + hi) / 2
        dark = row < thr
        rs = [r for r in runs(dark) if 3 <= r[1] - r[0] <= W / 15]
        if len(rs) < 8:
            continue
        widths = np.array([b - a for a, b in rs])
        med = np.median(widths)
        centers = np.array([(a + b) / 2 for a, b in rs])
        spacing = np.median(np.diff(centers))
        if med < 0.25 * spacing:  # thin lines between white keys, not black keys
            continue
        good = np.sum(np.abs(widths - med) <= max(2, 0.35 * med))
        counts[y] = good
    if counts.max() < 8:
        return None
    # the band: longest contiguous run of rows with a count near the best count
    best = None
    peak = counts.max()
    for a, b in runs(counts >= max(8, 0.6 * peak)):
        score = (b - a) * counts[a:b].mean()
        if best is None or score > best[0]:
            best = (score, a, b)
    return best[1], best[2]


BLACK_SLOT = {1: 1, 2: 3, 4: 6, 5: 8, 6: 10}  # white-key boundary (mod 7, counted from C) -> pitch class


def fit_black_grid(centers: np.ndarray):
    """Black keys sit on the lines between white keys, in groups of 2 and 3.
    Find white-key width and offset so the detected black keys land on those lines.
    Tolerates a few missing (covered) or extra (stray dark blobs) black keys.
    Returns (black notes, x0, white width, misfit)."""
    # 5 black keys per octave, 7 white keys per octave: the octave period gives the white width
    # (gaps inside a group vary a lot between visualizers, the octave doesn't)
    if len(centers) > 5:
        ww0 = float(np.median((centers[5:] - centers[:-5]) / 7))
    else:
        ww0 = float(np.median(np.diff(centers))) / 1.4
    best = None
    for ref in range(min(len(centers), 6)):  # which detected key to anchor on
        for p in BLACK_SLOT:                 # which slot that key is
            ww = ww0
            x0 = centers[ref] - ww * p
            for _ in range(4):
                k = np.round((centers - x0) / ww).astype(int)
                ok = np.isin(k % 7, list(BLACK_SLOT)) & (np.abs(centers - (x0 + ww * k)) < 0.3 * ww)
                if ok.sum() < 4:
                    break
                A = np.stack([np.ones(ok.sum()), k[ok]], 1)
                (x0, ww), *_ = np.linalg.lstsq(A, centers[ok], rcond=None)
            k = np.round((centers - x0) / ww).astype(int)
            res = np.abs(centers - (x0 + ww * k)) / ww
            ok = np.isin(k % 7, list(BLACK_SLOT)) & (res < 0.3)
            score = ok.sum() - res[ok].sum()
            if best is None or score > best[0]:
                best = (score, x0, ww, k, ok, res)
    _, x0, ww, k, ok, res = best
    m = int(np.ceil(max(0, -k.min()) / 7)) + 2  # keep the numbering positive
    k = k + 7 * m
    x0 = x0 - 7 * m * ww
    # shift numbering so it's MIDI-like (k counts white keys from some C): note = 12*(k//7) + pc
    notes = [12 * (int(kk) // 7) + BLACK_SLOT[int(kk) % 7] for kk in k[ok]]
    # x0 is the left edge of white key 0 of that numbering, which is white_index 0 (MIDI note 0, a C)
    return notes, float(x0), float(ww), (float(res[ok].mean()) if ok.any() else 1.0), ok


def white_index(n: int) -> int:
    """Number of white keys below note n (from MIDI 0)."""
    return sum(1 for m in range(n) if not is_black(m))


def detect_keyboard(frames: list[np.ndarray], lowest_key: int | None) -> Keyboard:
    med = np.median(np.stack(frames), axis=0).astype(np.uint8)
    gray = cv2.cvtColor(med, cv2.COLOR_BGR2GRAY)
    H, W = gray.shape
    band = find_black_band(gray)
    if band is None:
        raise SystemExit("Couldn't find a piano keyboard in the video. Is the whole keyboard visible?")
    y0, y1 = band
    ys = slice(y0 + (y1 - y0) // 4, y1 - (y1 - y0) // 4 + 1)
    row = gray[ys].astype(np.float32).mean(axis=0)
    lo, hi = np.percentile(row, 10), np.percentile(row, 90)
    dark = row < (lo + hi) / 2
    rs = [r for r in runs(dark) if 3 <= r[1] - r[0] <= W / 15]
    widths = np.array([b - a for a, b in rs])
    med_w = np.median(widths)
    rs = [r for r in rs if abs((r[1] - r[0]) - med_w) <= max(2, 0.4 * med_w)]
    centers = np.array([(a + b - 1) / 2 for a, b in rs])
    bw = float(np.median([b - a for a, b in rs]))
    notes, x0, ww, fit, ok = fit_black_grid(centers)
    centers = centers[ok]
    seen = dict(zip(notes, centers))  # black keys we actually saw, at their real positions
    if len(centers) < 5:
        raise SystemExit("Couldn't make sense of the keyboard's black keys.")

    # white key band: below the black keys, bright, until it stops being bright
    xs = slice(int(max(0, centers[0] - ww * 2)), int(min(W, centers[-1] + ww * 2)))
    y2 = y1
    # (the white part below the black keys is shorter than the black keys on every keyboard
    # style we've seen, so don't look further than that: below it there are often hands, a
    # reflection or a lit-up floor)
    bh = y1 - y0
    y_lim = min(H, y1 + int(1.1 * bh) + 2)
    row_med = np.array([np.median(gray[y, xs]) for y in range(y1, y_lim)]) if y1 < H else np.array([255.0])
    white_level = float(np.percentile(row_med[: max(3, len(row_med) // 3)], 75))
    for i, v in enumerate(row_med):
        if v < 0.6 * white_level and (i + 1 >= len(row_med) or row_med[i + 1] < 0.6 * white_level):
            break
        y2 = y1 + i + 1
    if y2 - y1 < 3:
        y2 = min(H, y1 + max(4, (y1 - y0) // 2))

    # horizontal extent of the keyboard: where the white band row is bright
    wrow = np.median(gray[y1 + (y2 - y1) // 4: y1 + 3 * (y2 - y1) // 4 + 1], axis=0)
    bright = wrow > 0.6 * np.percentile(wrow, 80)
    br = [r for r in runs(bright)]
    if br:
        left = min(a for a, b in br if b > centers[0] - 3 * ww)
        right = max(b for a, b in br if a < centers[-1] + 3 * ww)
    else:
        left, right = 0, W
    left = max(left, 0)
    right = min(right, W)

    # white keys whose centre lies inside the extent
    first_w = int(np.ceil((left - x0) / ww - 0.5 + 0.25))
    last_w = int(np.floor((right - x0) / ww - 0.5 - 0.25))
    # map white index -> note (relative numbering)
    wnotes = {}
    for n in range(notes[0] - 24, notes[-1] + 24):
        if not is_black(n):
            wnotes[white_index(n)] = n
    whites = [wnotes[i] for i in range(first_w, last_w + 1) if i in wnotes]
    if 48 <= len(whites) <= 54 and lowest_key is None:
        # looks like a full 88-key piano whose end keys are cut off or dim: snap to A0..C8
        a_cands = [n for n in range(whites[0] - 12, whites[0] + 13) if n % 12 == 9]
        lowA = min(a_cands, key=lambda n: abs(white_index(n) - white_index(whites[0])))
        whites = [n for n in range(lowA, lowA + 88) if not is_black(n)]

    blacks = [n for n in range(whites[0], whites[-1]) if is_black(n)]
    all_notes = sorted(set(whites) | set(blacks))
    lo_n, hi_n = all_notes[0], all_notes[-1]
    # choose transposition (whole octaves) so it reads as a real piano
    n_keys = hi_n - lo_n + 1
    if lowest_key is not None:
        shift = lowest_key - lo_n
        if shift % 12:
            log(f"  note: --lowest-key {note_name(lowest_key)} doesn't match the leftmost key's letter "
                f"({NOTE_NAMES[lo_n % 12]}); using the nearest octave")
            shift = round(shift / 12) * 12
    elif n_keys >= 85:
        shift = round((21 - lo_n) / 12) * 12  # 88-key piano starts on A0
    else:
        mid = (lo_n + hi_n) / 2
        shift = round((64 - mid) / 12) * 12  # put the middle of the keyboard near E4
    kb = Keyboard()
    kb.black_band = (y0, y1)
    kb.white_band = (y1, y2)
    kb.x_range = (left, right)
    bh = y1 - y0
    for n in all_notes:
        if is_black(n):
            cx = seen.get(n, x0 + ww * white_index(n))
            sx0, sx1 = int(cx - bw * 0.25), int(cx + bw * 0.25) + 1
            sy0, sy1 = int(y0 + bh * 0.45), int(y0 + bh * 0.8) + 1
        else:
            cx = x0 + ww * (white_index(n) + 0.5)
            sx0, sx1 = int(cx - ww * 0.25), int(cx + ww * 0.25) + 1
            wh = y2 - y1
            sy0, sy1 = int(y1 + wh * 0.25), int(y1 + wh * 0.75) + 1
        kb.keys.append(n + shift)
        kb.pts.append((max(0, sx0), max(0, sy0), min(W, max(sx1, sx0 + 1)), min(H, max(sy1, sy0 + 1))))
    log(f"  keyboard: {len(kb.keys)} keys, {note_name(kb.keys[0])} to {note_name(kb.keys[-1])}, "
        f"rows {y0}-{y2}, pattern fit {fit:.3f}")
    return kb


# ---------------------------------------------------------------- per-frame key colours

LANE_ROWS = 16


def lane_rects(kb: Keyboard, H: int):
    """For each key, a strip just above the keyboard where its falling notes pass (split in rows)."""
    y0, y1 = kb.black_band
    bh = y1 - y0
    top = max(0, int(y0 - 1.5 * bh))
    bot = max(top + LANE_ROWS, int(y0 - 0.5 * bh))
    rects = []
    for (x0, _, x1, _), n in zip(kb.pts, kb.keys):
        cx = (x0 + x1) / 2
        hw = max(1, (x1 - x0) / 2 * (0.6 if is_black(n) else 0.45))
        rects.append((max(0, int(cx - hw)), max(1, int(cx + hw) + 1)))
    return top, bot, rects


def to_lab(bgr):
    lab = cv2.cvtColor(bgr, cv2.COLOR_BGR2LAB).astype(np.float32)
    lab[..., 0] *= 100 / 255
    lab[..., 1:] -= 128
    return lab


def lane_values(fr, ltop, lbot, lrects, edges):
    # average the strip down to LANE_ROWS rows, then average each key's columns (via running sums)
    strip = cv2.resize(fr[ltop:lbot], (fr.shape[1], LANE_ROWS), interpolation=cv2.INTER_AREA)
    lane = to_lab(strip)  # rows x W x 3
    cs = np.concatenate([np.zeros((LANE_ROWS, 1, 3), np.float32), np.cumsum(lane, axis=1)], axis=1)
    a = np.array([r[0] for r in lrects])
    b = np.maximum(np.array([r[1] for r in lrects]), a + 1)
    vals = (cs[:, b] - cs[:, a]) / (b - a)[None, :, None]  # rows x K x 3
    return vals.transpose(1, 0, 2)


def scan_video(path: Path, kb: Keyboard, f0: int, f1: int, ref_frames):
    """Per frame: Lab colour of every key, and how much each row of every key's lane
    differs from the lane's background."""
    cap = cv2.VideoCapture(str(path))
    H = int(cap.get(cv2.CAP_PROP_FRAME_HEIGHT))
    ytop = max(0, kb.black_band[0] - 2)
    ybot = kb.white_band[1] + 2
    ltop, lbot, lrects = lane_rects(kb, H)
    edges = np.linspace(0, lbot - ltop, LANE_ROWS + 1).astype(int)
    kb.lane_rows_y = ltop + (edges[:-1] + edges[1:]) / 2
    # lane background from the sample frames (falling notes move, the background mostly doesn't)
    lref = np.median(np.stack([lane_values(f, ltop, lbot, lrects, edges) for f in ref_frames]), axis=0)
    # the same strip at a finer horizontal resolution, to see where each falling bar actually is
    W = int(cap.get(cv2.CAP_PROP_FRAME_WIDTH))
    ww = np.median(np.diff([(p[0] + p[2]) / 2 for p, n in zip(kb.pts, kb.keys) if not is_black(n)]))
    nb = int(max(16, min(W, W / max(1.0, ww / 6))))
    kb.col_x = (np.arange(nb) + 0.5) * W / nb
    kb.white_w = float(ww)

    def colbins(fr):
        return to_lab(cv2.resize(fr[ltop:lbot], (nb, LANE_ROWS), interpolation=cv2.INTER_AREA))

    cref = np.median(np.stack([colbins(f) for f in ref_frames]), axis=0)
    cap.set(cv2.CAP_PROP_POS_FRAMES, f0)
    K = len(kb.keys)
    keyv, laned, lanec, cold = [], [], [], []
    total = f1 - f0
    for k in range(total):
        ok, fr = cap.read()
        if not ok:
            break
        lab = to_lab(fr[ytop:ybot])
        kv = np.empty((K, 3), np.float32)
        for i, (x0, y0, x1, y1) in enumerate(kb.pts):
            kv[i] = lab[y0 - ytop:y1 - ytop, x0:x1].reshape(-1, 3).mean(axis=0)
        keyv.append(kv)
        lv = lane_values(fr, ltop, lbot, lrects, edges)
        laned.append(np.linalg.norm(lv - lref, axis=2).astype(np.float16))
        lanec.append(lv[:, LANE_ROWS // 2].astype(np.float16))
        cold.append(np.linalg.norm(colbins(fr) - cref, axis=2).astype(np.float16))
        if k % 600 == 0:
            log(f"  reading frames... {100 * k // max(1, total)}%")
    cap.release()
    return (np.array(keyv), np.array(laned, np.float32), np.array(lanec, np.float32),
            np.array(cold))


def level_threshold(sample: np.ndarray, floor_min: float):
    noise = float(np.percentile(sample, 90))
    cand = sample[sample > noise * 3 + 6]
    lit = float(np.median(cand)) if cand.size > 50 else noise * 3 + 20
    return max(floor_min, noise + 0.4 * (lit - noise)), noise, lit


def segments(mask: np.ndarray):
    return [(int(a), int(b)) for a, b in runs(mask)]


def detect_notes(keyv, ld_rows, lanec, cold, kb: Keyboard, fps: float, sensitivity: float, mode: str = "auto"):
    F, K, _ = keyv.shape
    kref = np.median(keyv, axis=0)                      # resting colour of each key
    kd = np.linalg.norm(keyv - kref[None], axis=2)      # F x K colour change
    ld = np.median(ld_rows, axis=2)                     # a note bar covers the lane

    # frames where most keys changed at once are cuts / title cards / no keyboard: ignore them
    bad = (kd > 18).mean(axis=1) > 0.5
    # black and white keys light up differently (dark->colour vs white->tint): separate thresholds
    blk = np.array([is_black(n) for n in kb.keys])
    thr_k = np.zeros(K)
    lit_k = np.zeros(K)
    parts = []
    for mask, name in ((~blk, "white"), (blk, "black")):
        if not mask.any():
            continue
        t, noise, lit = level_threshold(kd[~bad][:, mask], 8.0)
        thr_k[mask], lit_k[mask] = t / sensitivity, lit
        parts.append(f"{name} keys {t / sensitivity:.0f} (resting ~{noise:.0f}, lit ~{lit:.0f})")
    lthr, lnoise, llit = level_threshold(ld[~bad], 8.0)
    lthr /= sensitivity
    log(f"  key light thresholds: {', '.join(parts)}; falling notes: {lthr:.0f}")

    kon = (kd > thr_k[None]) & ~bad[:, None]
    lon = (ld > lthr) & ~bad[:, None]
    # How fast do the notes fall? Compare the top and bottom rows of the lanes: the bottom row
    # sees the same bars some frames later. (Independent of the keys, which hands can cover.)
    R = ld_rows.shape[2]
    ys = kb.lane_rows_y
    y_key = kb.black_band[0]
    row_on = assign_bars(cold, kb, lthr) & ~bad[:, None, None]
    speed, corr_peak = estimate_speed(ld_rows, bad, ys, fps)
    use_lane = corr_peak > 0.5 and speed > 0
    if mode == "keys":
        use_lane = False
    row_lag = np.round((y_key - ys) / max(speed, 0.1)).astype(int) if use_lane else np.zeros(R, int)
    # note bar present at key time f: majority of lane rows, each read at its own delay
    aligned = np.zeros((F, K), np.float32)
    for j in range(R):
        L = row_lag[j]
        if L < F:
            aligned[L:] += row_on[:F - L, :, j]
    lane_present = aligned / R > 0.5
    best_lag = int(np.median(row_lag))

    # Which signal to trust per key colour. When the falling notes are clear but the lit keys only
    # catch a small part of them (real hands covering the keys, faint key light), read the notes
    # from the falling bars alone.
    lane_mode = np.zeros(K, bool)
    if mode == "notes" and not use_lane:
        log("  --mode notes: the falling notes weren't clear enough here, reading the keys instead")
    if use_lane:
        for mask, name in ((~blk, "white"), (blk, "black")):
            if not mask.any():
                continue
            lp = lane_present[:, mask] & ~bad[:, None]
            ko = kon[:, mask]
            recall = (lp & ko).sum() / max(1, lp.sum())        # falling notes that lit their key
            precision = (lp & ko).sum() / max(1, ko.sum())     # lit keys that had a falling note
            if mode == "notes" or (mode == "auto" and lp.sum() > 5 * fps and (recall < 0.6 or precision < 0.5)):
                lane_mode[mask] = True
                if mode == "auto":
                    log(f"  {name} keys: lighting matches the falling notes poorly "
                        f"({recall * 100:.0f}% / {precision * 100:.0f}%), reading them from the falling notes")

    notes = []
    for k in range(K):
        if lane_mode[k]:
            for s, e in segments(lane_present[:, k] & ~bad):
                if e - s < 2:
                    continue
                cut = [s]
                for t in gap_times(ld_rows[:, k], s, e, lthr, speed, kb):
                    if t - cut[-1] >= 2 and e - t >= 2:
                        cut.append(t)
                cut.append(e)
                for a, b in zip(cut, cut[1:]):
                    if b - a >= 2:
                        notes.append((k, a, b))
            continue
        d = kd[:, k]
        thr, lit = thr_k[k], lit_k[k]
        lo_thr = thr * 0.6
        # key-lit segments with hysteresis
        segs, on, start = [], False, 0
        for f in range(F):
            if bad[f]:
                if on:
                    segs.append((start, f))
                on = False
                continue
            if not on and d[f] > thr:
                on, start = True, f
            elif on and d[f] < lo_thr:
                segs.append((start, f))
                on = False
        if on:
            segs.append((start, F))
        for s, e in segs:
            if not use_lane:
                if e - s >= 2 or d[s:e].max() > thr * 1.5:
                    notes.append((k, s, e))
                continue
            if lane_present[s:e, k].mean() < 0.5 and d[s:e].max() < max(thr * 2, lit):
                continue  # light spilling over from a neighbouring key, no note falling here
            # split repeated notes: background rows between two bars while the key stays lit
            cut = [s]
            for t in gap_times(ld_rows[:, k], s, e, lthr, speed, kb, best_lag):
                if t - cut[-1] >= 2 and e - t >= 2:
                    cut.append(t)
            cut.append(e)
            for a, b in zip(cut, cut[1:]):
                if b - a >= 2 or d[a:b].max() > thr * 1.5:
                    notes.append((k, a, b))

    # note colours for the hand split: the falling bar's colour when the bars are readable
    # (that's the colour the video gives each hand), else the lit key's colour
    mid_lag = int(row_lag[LANE_ROWS // 2])
    cols = []
    for k, s, e in notes:
        if use_lane and s - mid_lag >= 0:
            cols.append(lanec[max(0, s - mid_lag):max(1, e - mid_lag), k].mean(axis=0))
        else:
            cols.append(keyv[s:e, k].mean(axis=0))
    cols = np.array(cols) if cols else np.zeros((0, 3))
    return notes, cols


def assign_bars(cold: np.ndarray, kb, lthr: float) -> np.ndarray:
    """F x K x rows: which key each falling bar belongs to, from where the bar actually is.
    A bar is a horizontal run of changed pixels in a lane row; it belongs to the key whose
    centre is nearest the run's centre (so a white key's wide bar doesn't also count for the
    black key beside it). Runs as wide as several keys (adjacent bars touching) go to every
    key whose centre they cover."""
    F, R, NB = cold.shape
    K = len(kb.keys)
    cx = np.array([(p[0] + p[2]) / 2 for p in kb.pts])
    blk = np.array([is_black(n) for n in kb.keys])
    xs = kb.col_x
    step = xs[1] - xs[0]
    ww = kb.white_w
    out = np.zeros((F, K, R), bool)
    on_all = cold > lthr
    for f in range(F):
        for r in range(R):
            row = on_all[f, r]
            if not row.any():
                continue
            for a, b in runs(row):
                x0, x1 = xs[a] - step / 2, xs[b - 1] + step / 2
                width = x1 - x0
                if width < 0.25 * ww:
                    continue  # specks, sparkles
                if width <= 1.4 * ww:
                    k = int(np.argmin(np.abs(cx - (x0 + x1) / 2)))
                    out[f, k, r] = True
                else:
                    inside = (cx > x0 + 0.3 * ww) & (cx < x1 - 0.3 * ww)
                    pick = inside & ~blk if (inside & ~blk).any() else inside
                    out[f, pick, r] = True
    return out


def estimate_speed(ld_rows, bad, ys, fps):
    """Falling speed in px/frame from the delay between the top and bottom lane rows."""
    F = ld_rows.shape[0]
    good = ~bad
    top = ld_rows[good, :, 0].astype(np.float32)
    bot = ld_rows[good, :, -1].astype(np.float32)
    top = (top - top.mean(0)) / (top.std(0) + 1e-3)
    bot = (bot - bot.mean(0)) / (bot.std(0) + 1e-3)
    active = (ld_rows[good, :, 0].std(0) > 1.0)
    if active.sum() < 3 or top.shape[0] < 10:
        return 0.0, 0.0
    top, bot = top[:, active], bot[:, active]
    max_lag = min(int(fps * 3), top.shape[0] // 3)
    cs = np.array([(top[:len(top) - L] * bot[L:]).mean() for L in range(max_lag + 1)])
    L = int(np.argmax(cs))
    peak = float(cs[L])
    if L == 0:
        return 0.0, peak
    if 0 < L < max_lag:  # sub-frame refinement
        a, b, c = cs[L - 1], cs[L], cs[L + 1]
        den = a - 2 * b + c
        Lf = L + (0.5 * (a - c) / den if den != 0 else 0.0)
    else:
        Lf = float(L)
    return float((ys[-1] - ys[0]) / Lf), peak


def gap_times(rows: np.ndarray, s: int, e: int, lthr: float, speed: float, kb, lag: int = 0):
    """Frames (key time) where a gap between two falling bars reaches the key."""
    y_key = kb.black_band[0]
    ys = kb.lane_rows_y
    hits = []
    lookback = int(np.ceil((y_key - ys[0]) / max(speed, 0.1))) + 1
    for f in range(max(0, s - lookback), min(len(rows), e)):
        r = rows[f]
        on = r > lthr
        if on.sum() < 2:
            continue
        for j in range(1, len(r) - 1):
            up = r[:j].max()
            dn = r[j + 1:].max()
            if up > lthr and dn > lthr and r[j] < 0.6 * min(up, dn):
                hits.append(f + (y_key - ys[j]) / max(speed, 0.1))
                break
    hits = [h for h in hits if s + 2 <= h <= e - 2]
    out = []
    for h in sorted(hits):
        if out and h - out[-1][-1] < 3:
            out[-1].append(h)
        else:
            out.append([h])
    return [int(round(np.median(g))) for g in out]


def split_hands(notes, cols, kb: Keyboard):
    """Cluster note colours (hue in Lab a/b) into two groups. Returns hand id per note (0 left, 1 right)."""
    if len(notes) < 4:
        return [0] * len(notes), 1
    ab = cols[:, 1:3].astype(np.float32)
    crit = (cv2.TERM_CRITERIA_EPS + cv2.TERM_CRITERIA_MAX_ITER, 50, 0.1)
    _, lab, centers = cv2.kmeans(ab, 2, None, crit, 5, cv2.KMEANS_PP_CENTERS)
    lab = lab.ravel()
    sep = np.linalg.norm(centers[0] - centers[1])
    sizes = np.bincount(lab, minlength=2)
    if sep < 15 or sizes.min() < 0.05 * len(notes):
        return [0] * len(notes), 1
    pitch = np.array([kb.keys[k] for k, _, _ in notes])
    mean_pitch = [pitch[lab == c].mean() for c in (0, 1)]
    # real hands: the two colours sit in clearly different registers. If not, the colour
    # difference is something else (a gradient, lighting), so keep one track.
    if abs(mean_pitch[0] - mean_pitch[1]) < 7:
        return [0] * len(notes), 1
    right = int(np.argmax(mean_pitch))
    return [1 if c == right else 0 for c in lab], 2


# ---------------------------------------------------------------- MIDI

def write_midi(path: Path, events, n_tracks: int, bpm: float = 120.0):
    tpb = 480
    sec_to_tick = tpb * bpm / 60
    mf = mido.MidiFile(ticks_per_beat=tpb)
    names = ["Piano"] if n_tracks == 1 else ["Left Hand", "Right Hand"]
    for t in range(n_tracks):
        tr = mido.MidiTrack()
        mf.tracks.append(tr)
        tr.append(mido.MetaMessage("track_name", name=names[t], time=0))
        if t == 0:
            tr.append(mido.MetaMessage("set_tempo", tempo=mido.bpm2tempo(bpm), time=0))
        tr.append(mido.Message("program_change", program=0, channel=t, time=0))
        msgs = []
        for hand, note, s, e in events:
            if (hand if n_tracks == 2 else 0) != t:
                continue
            msgs.append((round(s * sec_to_tick), 1, note))
            msgs.append((round(e * sec_to_tick), 0, note))
        msgs.sort(key=lambda m: (m[0], m[1]))  # note-offs before note-ons at the same tick
        now = 0
        for tick, kind, note in msgs:
            tr.append(mido.Message("note_on" if kind else "note_off", note=note,
                                   velocity=80 if kind else 0, channel=t, time=tick - now))
            now = tick
    mf.save(str(path))


# ---------------------------------------------------------------- check sheet

def write_check_sheet(video: Path, kb: Keyboard, notes, hands, f0: int, f1: int, path: Path, n: int = 12):
    """Frames from the video with what was detected drawn under the keyboard, to eyeball errors."""
    if not notes:
        return
    starts = sorted(s for _, s, _ in notes)
    lo, hi = starts[0], max(e for _, _, e in notes)
    # pick frames with plenty going on, spread over the song
    picks = np.linspace(lo, hi - 1, n + 2)[1:-1].astype(int)
    cap = cv2.VideoCapture(str(video))
    W = int(cap.get(cv2.CAP_PROP_FRAME_WIDTH))
    H = int(cap.get(cv2.CAP_PROP_FRAME_HEIGHT))
    y_top = max(0, kb.black_band[0] - int(2.0 * (kb.white_band[1] - kb.black_band[0])))
    y_bot = kb.white_band[1]
    colors = [(255, 150, 40), (60, 200, 60)]
    tiles = []
    for f in picks:
        cap.set(cv2.CAP_PROP_POS_FRAMES, f0 + int(f))
        ok, fr = cap.read()
        if not ok:
            continue
        crop = fr[y_top:y_bot].copy()
        bar = np.full((22, W, 3), 30, np.uint8)
        for (k, s, e), h in zip(notes, hands):
            if s <= f < e:
                x0, _, x1, _ = kb.pts[k]
                cx = (x0 + x1) // 2
                cv2.rectangle(bar, (cx - 4, 4), (cx + 4, 18), colors[h % 2], -1)
                cv2.putText(bar, note_name(kb.keys[k]), (cx - 8, 16), 0, 0.28, (255, 255, 255), 1)
        t = (f0 + f) / max(1e-6, cap.get(cv2.CAP_PROP_FPS) or 30)
        cv2.putText(crop, f"{int(t // 60)}:{t % 60:04.1f}", (8, 22), 0, 0.6, (255, 255, 255), 2)
        tiles.append(np.vstack([crop, bar]))
    cap.release()
    if tiles:
        sheet = np.vstack(tiles)
        if sheet.shape[1] > 1280:
            sc = 1280 / sheet.shape[1]
            sheet = cv2.resize(sheet, None, fx=sc, fy=sc, interpolation=cv2.INTER_AREA)
        cv2.imwrite(str(path), sheet, [cv2.IMWRITE_JPEG_QUALITY, 85])


# ---------------------------------------------------------------- main

def main():
    ap = argparse.ArgumentParser(description="Falling-notes piano tutorial video -> MIDI")
    ap.add_argument("source", help="YouTube (or other) link, or a video file")
    ap.add_argument("--out", type=Path, help="output .mid (default: next to the video)")
    ap.add_argument("--start", type=parse_time, default=0.0, help="skip to this time (e.g. 0:12)")
    ap.add_argument("--end", type=parse_time, default=None, help="stop at this time (e.g. 3:40)")
    ap.add_argument("--lowest-key", type=parse_note, default=None,
                    help="name of the leftmost key shown, if the octave comes out wrong (e.g. A0, C2)")
    ap.add_argument("--sensitivity", type=float, default=1.0,
                    help="raise (e.g. 1.5) if notes are missed, lower (0.7) if extra notes appear")
    ap.add_argument("--mode", choices=["auto", "keys", "notes"], default="auto",
                    help="read the lit keys, the falling notes, or decide per video (default)")
    ap.add_argument("--one-track", action="store_true", help="don't split left/right hand")
    ap.add_argument("--keep-start", action="store_true",
                    help="keep the video's timing (default: the first note starts at 0.5 s)")
    ap.add_argument("--debug", action="store_true", help="save a picture showing where each key is read")
    args = ap.parse_args()

    src = args.source
    if re.match(r"https?://", src):
        here = Path(__file__).resolve().parent / "downloads"
        video = download(src, here)
    else:
        video = Path(src)
        if not video.exists():
            raise SystemExit(f"No such file: {video}")

    cap = cv2.VideoCapture(str(video))
    if not cap.isOpened():
        raise SystemExit(f"Couldn't open the video: {video}")
    fps = cap.get(cv2.CAP_PROP_FPS) or 30.0
    nframes = int(cap.get(cv2.CAP_PROP_FRAME_COUNT))
    f0 = int(args.start * fps)
    f1 = min(nframes, int(args.end * fps)) if args.end else nframes
    log(f"Video: {video.name}, {nframes / fps:.0f} s at {fps:.0f} fps")

    log("Finding the keyboard...")
    idxs = np.linspace(f0 + (f1 - f0) * 0.1, f0 + (f1 - f0) * 0.9, 41).astype(int)
    frames = read_frames_at(cap, idxs)
    cap.release()
    kb = detect_keyboard(frames, args.lowest_key)

    if args.out:
        out = args.out
    elif re.match(r"https?://", src):
        out = Path(__file__).resolve().parent / (re.sub(r"\s*\[[^\]]+\]$", "", video.stem) + ".mid")
    else:
        out = video.with_suffix(".mid")
    if args.debug:
        dbg = frames[len(frames) // 2].copy()
        for (x0, y0, x1, y1), n in zip(kb.pts, kb.keys):
            cv2.rectangle(dbg, (x0, y0), (x1 - 1, y1 - 1), (0, 0, 255) if is_black(n) else (255, 0, 255), 1)
            if n % 12 == 0:
                cv2.putText(dbg, note_name(n), (x0 - 4, kb.white_band[1] - 4), 0, 0.35, (0, 0, 255), 1)
        cv2.imwrite(str(out.with_name(out.stem + "_keys.png")), dbg)

    log("Watching the keys...")
    keyv, ld_rows, lanec, cold = scan_video(video, kb, f0, f1, frames)
    notes, cols = detect_notes(keyv, ld_rows, lanec, cold, kb, fps, args.sensitivity, args.mode)
    if not notes:
        raise SystemExit("No notes found. Try --sensitivity 2, or check the _keys.png from --debug.")
    hands, n_tracks = ([0] * len(notes), 1) if args.one_track else split_hands(notes, cols, kb)

    events = []
    for (k, s, e), h in zip(notes, hands):
        events.append((h, kb.keys[k], (f0 + s) / fps, (f0 + e) / fps))
    if not args.keep_start:
        first = min(ev[2] for ev in events)
        events = [(h, n, s - first + 0.5, e - first + 0.5) for h, n, s, e in events]
    write_midi(out, events, n_tracks)
    check = out.with_name(out.stem + "_check.jpg")
    write_check_sheet(video, kb, notes, hands, f0, f1, check)
    dur = max(e for _, _, _, e in events)
    log(f"\nDone: {len(events)} notes, {dur:.0f} s, "
        f"{'left + right hand tracks' if n_tracks == 2 else 'one track'}")
    log(f"Saved {out}")
    log(f"Check picture: {check.name} (the squares under each keyboard are the notes it heard)")


if __name__ == "__main__":
    main()
