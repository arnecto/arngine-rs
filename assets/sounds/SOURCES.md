# Sound sources

Every file here is cut from a recording on [Freesound](https://freesound.org) that its author released under **CC0 1.0** (Creative Commons Zero, public domain dedication, <https://creativecommons.org/publicdomain/zero/1.0/>). The licence was checked on each sound's own page on 2026-12-19. No attribution is required; it is given here so the files can be traced.

Freesound serves the original upload only to signed-in users, so each file was made from the page's high-quality preview (MP3, 44.1 or 48 kHz, about 170 to 200 kbit/s) instead.

## Common edits

All files: decoded to mono (channels averaged), resampled to 44,100 Hz, a 25 Hz high-pass (60 to 80 Hz where noted) against rumble and DC, 16-bit PCM with triangular dither. Loudness measured with ffmpeg's EBU R128 meter:

- One-shots are set to a loudest momentary loudness (400 ms) of -16 LUFS, with sample peaks kept at -1 dBFS or below by a look-ahead peak limiter (1 ms look-ahead, 60 ms release, at most 6 dB; where it was not enough the whole file was turned down). Cut a few ms before the first sample above -30 dB of the peak (-12 dB for `impact_heavy`), ended where the sound falls below -45 to -60 dB of its peak, short fade-in and fade-out.
- Loops are set to an integrated loudness of -18 LUFS. The loop points are searched so that the sound after the loop end matches the start in waveform and level, and that sound is cross-faded into the start (equal power), so the loop repeats without a click or a dip.

Times below are in the preview, in seconds.

## Files

| File | Title | Author | Page | Licence | Edits |
|------|-------|--------|------|---------|-------|
| `engine_loop.wav` | Vehicle_Car_Peugeot_308_Idle_Exterior_Loop_Mono_02.wav | Nox_Sound | <https://freesound.org/people/Nox_Sound/sounds/522225/> | CC0 1.0 | 10.15 to 12.38 s, looped as 2.079 s with a 150 ms cross-fade; +10.5 dB. |
| `tyre_loop.wav` | Chrysler LHS tire squeal 04 (04-25-2009).wav | audible-edge | <https://freesound.org/people/audible-edge/sounds/71739/> | CC0 1.0 | 7.34 to 9.86 s (steady squeal), 80 Hz high-pass, looped as 2.273 s with a 250 ms cross-fade; +1.7 dB. |
| `scrape_loop.wav` | Metal Scrape | magnuswaker | <https://freesound.org/people/magnuswaker/sounds/530075/> | CC0 1.0 | 0.07 to 0.95 s, 60 Hz high-pass, looped as 0.727 s with a 150 ms cross-fade; -4.6 dB. |
| `impact_light.wav` | MTLimpt_Metal Impact Medium Bang Resonate x17 | harrisonlace | <https://freesound.org/people/harrisonlace/sounds/798843/> | CC0 1.0 | The second hit (a hand smacking an empty car body), 1.42 to 2.30 s; -0.3 dB, limiter 0.4 dB. |
| `impact_heavy.wav` | Car Crash | squareal | <https://freesound.org/people/squareal/sounds/237375/> | CC0 1.0 | From the crash at 0.41 s, 2.8 s long with a 0.6 s fade-out (the lead-in before the crash removed); -0.9 dB, limiter 0.3 dB. |
| `glass_crack.wav` | Car windshield crack | Sanderboah | <https://freesound.org/people/Sanderboah/sounds/806423/> | CC0 1.0 | 0 to 1.6 s with a 0.3 s fade-out, 60 Hz high-pass; +8.1 dB, limiter 6 dB (the clicks are sharp, so the file stays at -20 LUFS momentary). |
| `glass_shatter.wav` | Glass Break | avrahamy | <https://freesound.org/people/avrahamy/sounds/141563/> | CC0 1.0 | 0.20 to 1.68 s, 60 Hz high-pass, 0.35 s fade-out (the recording stops abruptly); +4.5 dB. |
| `part_clank.wav` | Clank Car Crash Collision | qubodup | <https://freesound.org/people/qubodup/sounds/151624/> | CC0 1.0 | 0 to 0.53 s, 0.1 s fade-out; -4.6 dB. Its author made it from "crash.wav" by moxobna (<https://freesound.org/people/moxobna/sounds/40158/>), also CC0 1.0. |

Notes from the pages: the windshield crack is, by its author's description, a large mirror cracking; the heavy impact is a layered effect (a box of grit and broken glass and a hit filing cabinet), not a recorded car crash; the light impact is a real car body hit by hand; the tyre recording has some distortion according to its author.
