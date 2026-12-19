"""Synthesizes the placeholder sounds of the car scene and writes them next to this file.

Run: python assets/sounds/make_sounds.py

Only the Python standard library is used, and every random number comes from a seeded
generator, so a run gives the same files byte for byte. Nothing is recorded or downloaded:
each sound is built from sine partials, filtered noise and decaying envelopes.

Format: WAV, 16-bit PCM, mono, 22,050 Hz (about 44 KB per second). Loops (names ending in
"_loop") repeat without a click: tonal ones hold a whole number of periods, noisy ones are
cross-faded from their end into their start, and filters run over three copies of a loop so
that only the settled middle copy is kept.

Files:
  impact_light.wav   a dull knock (light hits)
  impact_heavy.wav   a boom with crunch and ringing metal (hard hits)
  glass_crack.wav    a few sharp clicks
  glass_shatter.wav  a burst and falling shards
  part_clank.wav     a hollow metal clank (a part coming loose or off)
  engine_loop.wav    an engine at a fixed speed; the game changes its pitch
  tyre_loop.wav      a tyre screech
  scrape_loop.wav    metal grinding along concrete
"""

import math
import os
import random
import struct
import wave

RATE = 22050
SEED = 20261219
HERE = os.path.dirname(os.path.abspath(__file__))
TAU = 2.0 * math.pi


def samples(seconds):
    return int(round(seconds * RATE))


def silence(seconds):
    return [0.0] * samples(seconds)


def add(target, source, start=0):
    """Adds `source` into `target` from sample `start` on (clipped at the end)."""
    for i, value in enumerate(source):
        j = start + i
        if j >= len(target):
            break
        target[j] += value


def noise(rng, count):
    return [rng.uniform(-1.0, 1.0) for _ in range(count)]


def decay(count, seconds, attack=0.002):
    """An envelope rising over `attack` seconds, then falling by e every `seconds`."""
    rise = max(1, samples(attack))
    return [
        min(1.0, (i + 1) / rise) * math.exp(-i / (seconds * RATE)) for i in range(count)
    ]


def times(signal, envelope):
    return [s * e for s, e in zip(signal, envelope)]


def partial(freq, seconds, decay_s, phase=0.0, sweep_to=None):
    """A decaying sine; with `sweep_to`, the frequency glides there exponentially."""
    count = samples(seconds)
    out = []
    angle = phase
    for i in range(count):
        if sweep_to is None:
            f = freq
        else:
            f = sweep_to + (freq - sweep_to) * math.exp(-i / (0.08 * RATE))
        angle += TAU * f / RATE
        out.append(math.sin(angle))
    return times(out, decay(count, decay_s))


def biquad(signal, kind, freq, q):
    """RBJ cookbook biquad: kind is "low", "high" or "band" (constant peak gain)."""
    w = TAU * freq / RATE
    cos_w, alpha = math.cos(w), math.sin(w) / (2.0 * q)
    if kind == "low":
        b = [(1 - cos_w) / 2, 1 - cos_w, (1 - cos_w) / 2]
    elif kind == "high":
        b = [(1 + cos_w) / 2, -(1 + cos_w), (1 + cos_w) / 2]
    else:
        b = [alpha, 0.0, -alpha]
    a = [1 + alpha, -2 * cos_w, 1 - alpha]
    b = [x / a[0] for x in b]
    a1, a2 = a[1] / a[0], a[2] / a[0]
    out = []
    x1 = x2 = y1 = y2 = 0.0
    for x in signal:
        y = b[0] * x + b[1] * x1 + b[2] * x2 - a1 * y1 - a2 * y2
        x2, x1, y2, y1 = x1, x, y1, y
        out.append(y)
    return out


def normalize(signal, peak):
    top = max(abs(s) for s in signal) or 1.0
    return [s * peak / top for s in signal]


def fade_out(signal, seconds):
    count = min(len(signal), samples(seconds))
    for i in range(count):
        signal[len(signal) - count + i] *= 1.0 - (i + 1) / count
    return signal


def settled_loop(make_period, filters):
    """Filters three copies of one period and keeps the middle one, so that the loop
    joins without a jump."""
    period = make_period()
    signal = period * 3
    for f in filters:
        signal = f(signal)
    n = len(period)
    return signal[n : 2 * n]


def crossfaded_loop(signal, length, fade):
    """The first `length` samples of `signal`, whose start is cross-faded with what follows
    sample `length`, so that the end runs into the start smoothly."""
    out = signal[:length]
    for i in range(fade):
        w = i / fade
        out[i] = signal[length + i] * (1.0 - w) + out[i] * w
    return out


def impact_light(rng):
    out = silence(0.35)
    add(out, [s * 1.0 for s in partial(150.0, 0.35, 0.07, sweep_to=70.0)])
    knock = times(biquad(noise(rng, samples(0.1)), "band", 900.0, 1.2), decay(samples(0.1), 0.02))
    add(out, [s * 2.5 for s in knock])
    for freq, level in [(1310.0, 0.12), (2140.0, 0.08)]:
        add(out, [s * level for s in partial(freq, 0.3, 0.06, rng.uniform(0, TAU))])
    return fade_out(normalize(out, 0.89), 0.03)


def impact_heavy(rng):
    out = silence(0.8)
    add(out, partial(75.0, 0.8, 0.22, sweep_to=38.0))
    # Crunch: a dense run of small noise grains that thins out.
    crunch = silence(0.4)
    for _ in range(140):
        t = rng.expovariate(1.0 / 0.08)
        if t >= 0.35:
            continue
        length = samples(rng.uniform(0.004, 0.02))
        grain = times(noise(rng, length), decay(length, length / RATE / 3, 0.0005))
        add(crunch, [g * rng.uniform(0.3, 1.0) * math.exp(-t / 0.15) for g in grain], samples(t))
    add(out, [s * 0.9 for s in biquad(biquad(crunch, "low", 3500.0, 0.7), "high", 150.0, 0.7)])
    # Bent metal: inharmonic partials.
    for freq, level, length in [(311.0, 0.25, 0.35), (523.0, 0.2, 0.3), (887.0, 0.16, 0.25),
                                (1294.0, 0.12, 0.2), (1871.0, 0.08, 0.15)]:
        add(out, [s * level for s in partial(freq, 0.8, length, rng.uniform(0, TAU))])
    return fade_out(normalize(out, 0.89), 0.1)


def glass_crack(rng):
    out = silence(0.3)
    for _ in range(5):
        t = rng.uniform(0.0, 0.14)
        length = samples(rng.uniform(0.003, 0.008))
        click = times(noise(rng, length), decay(length, length / RATE / 2.5, 0.0002))
        add(out, [c * rng.uniform(0.5, 1.0) for c in click], samples(t))
    out = biquad(out, "high", 2800.0, 0.7)
    add(out, [s * 0.25 for s in partial(4600.0, 0.3, 0.04)])
    return fade_out(normalize(out, 0.89), 0.02)


def glass_shatter(rng):
    out = silence(1.0)
    burst = times(noise(rng, samples(0.25)), decay(samples(0.25), 0.05))
    add(out, [b * 0.8 for b in biquad(burst, "high", 2500.0, 0.7)])
    for _ in range(70):
        t = min(0.9, rng.expovariate(1.0 / 0.22))
        freq = rng.uniform(2500.0, 7500.0)
        level = rng.uniform(0.15, 0.5) * math.exp(-t / 0.5)
        ping = partial(freq, 0.1, rng.uniform(0.015, 0.05), rng.uniform(0, TAU))
        add(out, [p * level for p in ping], samples(t))
    return fade_out(normalize(out, 0.89), 0.1)


def part_clank(rng):
    out = silence(0.6)
    for freq, level, length in [(182.0, 0.3, 0.3), (411.0, 0.35, 0.25), (693.0, 0.25, 0.2),
                                (1152.0, 0.15, 0.12), (1730.0, 0.08, 0.08)]:
        add(out, [s * level for s in partial(freq, 0.6, length, rng.uniform(0, TAU))])
    click = times(biquad(noise(rng, samples(0.03)), "band", 1500.0, 1.0), decay(samples(0.03), 0.006))
    add(out, [c * 1.5 for c in click])
    return fade_out(normalize(out, 0.89), 0.05)


def engine_loop(rng):
    # 20 firing pulses of 40 Hz in 0.5 s; each pulse a little stronger or weaker.
    firing, count = 40.0, 20
    gains = [rng.uniform(0.85, 1.15) for _ in range(count)]
    grain = [rng.uniform(-1.0, 1.0) for _ in range(samples(0.5))]

    def period():
        n = samples(count / firing)
        out = []
        for i in range(n):
            t = i / RATE
            cycle = int(t * firing) % count
            within = t * firing - int(t * firing)
            tone = sum(math.sin(TAU * firing * k * t) / k ** 0.9 for k in range(1, 13))
            # A sharp rise and a decay in every firing period.
            pulse = math.exp(-within * 5.0) * gains[cycle]
            out.append(tone * (0.45 + 0.55 * pulse) + grain[i] * 0.35 * pulse)
        return out

    def low(signal):
        return biquad(biquad(signal, "low", 1400.0, 0.7), "low", 1400.0, 0.7)

    return normalize(settled_loop(period, [low, lambda s: biquad(s, "high", 30.0, 0.7)]), 0.7)


def tyre_loop(rng):
    length, fade = samples(0.6), samples(0.15)
    hiss = biquad(noise(rng, length + fade), "band", 1150.0, 5.0)
    hiss = crossfaded_loop(hiss, length, fade)
    out = []
    for i in range(length):
        t = i / RATE
        # 950 Hz with a 25/3 Hz wobble: whole numbers of both in 0.6 s, so it loops.
        wobble = 25.0 / 3.0
        angle = TAU * 950.0 * t + (25.0 / wobble) * math.sin(TAU * wobble * t)
        out.append(math.sin(angle) * 0.6 + hiss[i] * 3.0)
    return normalize(out, 0.7)


def scrape_loop(rng):
    length, fade = samples(0.6), samples(0.15)
    total = length + fade
    grind = biquad(noise(rng, total), "band", 2400.0, 1.8)
    rough = biquad(noise(rng, total), "low", 35.0, 0.7)
    rough = [abs(r) for r in rough]
    peak = max(rough) or 1.0
    rumble = biquad(noise(rng, total), "low", 300.0, 0.7)
    mixed = [g * (0.3 + 0.7 * r / peak) * 2.0 + u * 0.8 for g, r, u in zip(grind, rough, rumble)]
    return normalize(crossfaded_loop(mixed, length, fade), 0.7)


def write(name, signal):
    path = os.path.join(HERE, name)
    frames = b"".join(
        struct.pack("<h", int(round(max(-1.0, min(1.0, s)) * 32767))) for s in signal
    )
    with wave.open(path, "wb") as out:
        out.setnchannels(1)
        out.setsampwidth(2)
        out.setframerate(RATE)
        out.writeframes(frames)
    print(f"{name}: {len(signal) / RATE:.2f} s, {os.path.getsize(path)} bytes")


def main():
    rng = random.Random(SEED)
    for name, make in [
        ("impact_light.wav", impact_light),
        ("impact_heavy.wav", impact_heavy),
        ("glass_crack.wav", glass_crack),
        ("glass_shatter.wav", glass_shatter),
        ("part_clank.wav", part_clank),
        ("engine_loop.wav", engine_loop),
        ("tyre_loop.wav", tyre_loop),
        ("scrape_loop.wav", scrape_loop),
    ]:
        write(name, make(rng))


if __name__ == "__main__":
    main()
