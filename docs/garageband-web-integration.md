# GarageBand-Web integration in AQUILA

This is a native AQUILA integration, not a browser window embedded in the DAW.

## Musical typing keyboard

The on-screen keyboard appears when AQUILA's existing **Typing keyboard** mode is enabled (Ctrl+T or the toolbar keyboard button). It is a three-octave, mouse-playable keybed with note labels and the existing QWERTY typing keys printed on the matching notes. Pointer-dragging across the keybed performs a glissando. Notes use AQUILA's selected-channel audition path and are released on pointer-up or when the pointer leaves the keybed.

The keybed follows AQUILA's existing typing-keyboard octave and key/scale configuration. Notes outside an active scale are visibly dimmed and disabled. Its configuration control opens the same key, scale and octave menu as the computer typing keyboard.

## GarageBand-Web curated SoundFont presets

The native ML Pure Player catalogue includes 24 named presets adapted from GarageBand-Web's `src/lib/daw/soundfont-catalog.ts`. They map to General MIDI bank/program values in AQUILA's optional GeneralUser GS SF2 library:

| GarageBand-Web preset | Native bank | Program |
| --- | ---: | ---: |
| Drawbar Organ (B3 Gospel) | 0 | 16 |
| Warm Ambient Swell Pad | 0 | 89 |
| Grand Cathedral Piano | 0 | 0 |
| Lush Choir Aahs | 0 | 52 |
| Shimmer Strings Ensemble | 0 | 48 |
| Orchestral Chimes & Bells | 0 | 14 |
| Bubbling Percussive Organ | 0 | 17 |
| Clean Skank Guitar | 0 | 27 |
| Roots Dub Brass Section | 0 | 61 |
| Augustus Melodica Lead | 0 | 22 |
| Dusty 90s Rhodes EP | 0 | 4 |
| Deep Dub Sub-Bass | 0 | 33 |
| Boom-Bap Upright Bass | 0 | 32 |
| Lo-Fi Vinyl Upright Piano | 0 | 2 |
| West Coast G-Synth Lead | 0 | 80 |
| Sub Drop & Sci-Fi Sweep | 0 | 127 |
| Reverse Cymbal Riser | 0 | 119 |
| Dub Siren & Laser Zap | 0 | 125 |
| Vinyl Crackle & Tape Noise | 0 | 122 |
| 90s Orchestral Hit | 0 | 55 |
| Thunder & Rain Ambience | 0 | 122 |
| Nyabinghi & Rimshot Kit | 128 | 0 |
| TR-808 Sub & Boom Kit | 128 | 25 |
| TR-909 Punch Kit | 128 | 24 |

**Important audio-source distinction:** these are native GM mappings, not byte-for-byte copies of GarageBand-Web's SF3 recordings. GarageBand-Web fetches its GM banks from `soundfonts.pages.dev` / `marmooo/free-soundfonts` (GeneralUser GS v1.472, FluidR3 v3.1, SGM v2.01 and 90's Retro Vintage v1.05). AQUILA's vendored FluidSynth build has SF3 decoding disabled, so these entries use equivalent GM bank/program values in the supported GeneralUser GS SF2 library. GeneralUser GS is downloaded only through AQUILA's existing user-approved, size- and SHA-256-verified library flow, with its licence retained.

## Exact sampled-instrument matches already in AQUILA

Three GarageBand-Web sampled instruments can use the same underlying Greg Sullivan sample collection that AQUILA already carries in its native SFZ pack library. The catalogue aliases below select those existing packs directly:

| GarageBand-Web instrument | AQUILA native pack |
| --- | --- |
| CP80 Electric Grand | Greg Sullivan Electric Grand CP80 |
| Pianet T | Greg Sullivan Pianet T |
| Wurlitzer EP200 | Greg Sullivan Wurlitzer EP200 |

These packs share the verified `sullivan-v1.zip` sample archive in AQUILA's existing optional Instrument Packs workflow. They are exact source-family matches, not GM substitutes. Their original CC BY 3.0 attribution remains applicable.

## Sampled instruments and licensing

GarageBand-Web's repository does not contain the complete audio sample collection. Its `smplr`-based instrument engine fetches samples lazily at runtime from upstream projects and caches them in the browser. Upstream sources recorded by the GarageBand-Web project include:

- Splendid Grand Piano (public-domain sample set, as credited by its source).
- FluidR3 GM string ensemble samples (CC BY 3.0).
- Greg Sullivan / kinwie CP-80, Pianet T and Wurlitzer SFZ sets (CC BY 3.0).
- Versilian Community Sample Library TX81Z samples (CC0 1.0).
- Public-domain drum-machine recordings from the smpldsnds drum-machine archive.
- MIDI.js SoundFonts / MusyngKite (CC BY-SA 3.0), plus the other credits in GarageBand-Web's `SOUNDFONT_CREDITS.md`.

Those remote recordings are not copied into AQUILA by this change. Their licences, sample URLs, file formats and compatibility need to be verified before each set is added to AQUILA's SFZ/SF2 or sample-loader catalogue. A preset name or URL is not itself a sample migration. This document records the outstanding work rather than representing unavailable recordings as bundled sounds.

## Source project and attribution

- GarageBand-Web: https://github.com/Joshiego232/GarageBand-Web
- SoundFont preset catalogue: `src/lib/daw/soundfont-catalog.ts`
- Instrument preset metadata: `src/lib/daw/instrumentPresets.ts`
- Sampled instrument engine: `src/lib/daw/sampled-instruments.ts`
- Credits: `SOUNDFONT_CREDITS.md` and `docs/SAMPLE_ATTRIBUTION.md`
