# Credits

AQUILA is built on other people's work. This page lists what it uses, including the materials whose origin we could not trace.

**Is something here yours?** If you want a different credit, or want it taken out, [open an issue](https://github.com/ajdohaxhia/AQUILA/issues) and we will do it.

## The programs AQUILA comes from

| Program | By | What AQUILA takes from it | License |
| --- | --- | --- | --- |
| [Lemon Studio](https://github.com/ItsAlphaNeon/Lemon-Studio) | ItsAlphaNeon and contributors | The program it started from | GPL-3.0-or-later |
| ML Studio | Michael Lane and contributors | The version AQUILA continues, up to ML Studio 1.2 | GPL-3.0-or-later |
| [Gridline Plasma](https://github.com/lolitemaultes/Gridline) | lolitemaultes | The synthesizer behind ML Plasma | GPL-3.0-only |
| [SoundCraft](https://github.com/storytold/soundcraft) | ArtCraft Team and the SoundCraft contributors | AAF import, room tone, the audio clip check, speaker layouts and panning, and the AAF session used in tests | MIT or Apache-2.0; the AAF reader is MIT |

## Sounds, phrases and fonts

| Material | Where it is | From | License |
| --- | --- | --- | --- |
| Drum kit samples | `plugins/ml-drums/resources/default_samples` | Made by slammer for Autokit (REXIST) | GPL-3.0 |
| Groove phrases | `crates/os-app/assets/arranger` (MIDI files and `rhythm-library.zip`) and the Arranger's own list | [Groove MIDI Dataset](https://magenta.tensorflow.org/datasets/groove) by Google; the library of [Musical MIDI Accompaniment](https://mellowood.ca/mma/) by Robert van der Poel and contributors; Starter Grooves by ML Studio | CC BY 4.0, excerpted and remapped; GPL; CC0 |
| Drums of the Arranger | `plugins/ml-pure-player/arranger` | [Naked Drums](https://github.com/sfzinstruments/WilkinsonAudio.NakedDrums) by Wilkinson Audio; [Virtuosity Drums](https://versilian-studios.com/virtuosity-drums/) by Versilian Studios and Karoryfer, played by Austin McMahon; Big Rusty Drums by [Karoryfer](https://shop.karoryfer.com/pages/free-samples) | CC BY 4.0; CC0; CC0 |
| Basses of the Arranger | The same folder | Black And Blue Basses, Meatbass and Swagbass by Karoryfer | CC0 |
| Pianos of the Arranger | The same folder | [Salamander Grand Piano](https://sfzinstruments.github.io/pianos/salamander/) by Alexander Holm; [Upright Piano KW](https://github.com/freepats/upright-piano-KW) by FreePats; [CP80, Pianet T and Wurlitzer EP200](https://github.com/sfzinstruments/GregSullivan.E-Pianos) by Greg Sullivan | CC BY 3.0; CC0; CC BY 3.0 |
| Guitars of the Arranger | The same folder | Two sounds from [GeneralUser GS](https://github.com/mrbumpy409/GeneralUser-GS) by S. Christian Collins | GeneralUser GS License 2.0 |
| S950 and SP-1200 libraries | `plugins/lemon-chop/src/sampler12/editor` | Akai factory disks recovered by Rutger Verberkmoes; SP-1200 disks supplied to ML Studio | With permission, see the notices |
| TIME-12 1.2.3 | `crates/os-app/assets/time12` | Tilr; the Windows build has ML Studio's display change | GPL-3.0 |
| FluidSynth test files and Vintage Dreams Waves | `plugins/ml-pure-player/vendor/fluidsynth` | FluidSynth; Ian Wilson | LGPL-2.1-or-later; freeware, unmodified |
| Noto Sans CJK | `crates/os-ui/fonts/NotoCJK` | Adobe and Google | SIL Open Font License 1.1 |
| Icons | `crates/os-app/assets/channel-icons` and `crates/os-ui` | [Tabler Icons](https://github.com/tabler/tabler-icons), [Lucide](https://github.com/lucide-icons/lucide) and [IconOven](https://iconoven.com/licence/icons) | MIT; ISC; MIT |
| Headphone curves | `crates/os-app/assets/headphones` | [AutoEq](https://github.com/jaakkopasanen/AutoEq) by Jaakko Pasanen, with presets by SeokHwan-BAE1234 and by oratory1990 through [OPRA](https://github.com/opra-project/OPRA) | MIT; CC BY-SA 4.0 for the OPRA preset |

## What AQUILA can download

Nothing here comes with the program. A feature downloads its own files, from the people who publish them, when you ask for it.

| Download | From | License |
| --- | --- | --- |
| Starter Pack | [Stargate](https://github.com/stargatedaw/stargate-sample-pack) and [VCSL](https://github.com/sgossner/VCSL) | CC0 |
| Loop Starter | [Freesound Loop Dataset](https://doi.org/10.5281/zenodo.3967852); a text file in the pack names the author of every loop | CC0 and CC BY 3.0 |
| Stem separation | [Demucs](https://github.com/adefossez/demucs) by Meta, exported to ONNX by [StemSplit](https://github.com/StemSplit/demucs-onnx) and run by [rten](https://github.com/robertknight/rten); and a drum model through [mdxnet-infer](https://github.com/openmirlab/mdxnet-infer) | See their pages |
| Audio to MIDI | Dettato by [KobiMusic](https://huggingface.co/kobimusic) | Apache-2.0 |
| ML Audio Visualizer | [AudioVisualizer](https://github.com/mtyas/AudioVisualizer) by mtyas | AGPL-3.0-or-later |
| Video | [FFmpeg](https://ffmpeg.org) | GPL |

## Plug-ins by others

They come with every download, just as their authors released them, and are loaded when you use them. Each has its own licence, and the link leads to its source. Thank you to everybody who made them.

<!-- plug-ins by others: written by packaging/plugins/collect.py -->
| Plug-in | What it is | By | Licence |
| --- | --- | --- | --- |
<!-- end of the plug-ins by others -->

## Materials without a documented origin

These came with ML Studio 1.2. The files we received do not say who made them or under which license. We keep them, we say so here, and we take out any of them if its owner asks.

| Material | Where it is | What we know |
| --- | --- | --- |
| 39 pictures of synthesizers in ML Arcade | `crates/os-app/assets/arcade` | From SWTD Audio's public catalogue; the plug-ins have open licenses, the pictures are not mentioned |
| 17 pictures of the Original mixer | `crates/os-app/assets/original-mixer` | Nothing |
| Photos of a drum kit, a guitar and a synth | `crates/os-app/assets/arranger` | Nothing |
| Pictures of the players in the Arranger, the ML Vocoder panel and the ML Aero background | `players.png`, `face.png`, `fl_aero.png` | Made with an image generator, by the data inside the files; not by whom |
| Four pictures of the 12-bit sampler | `plugins/lemon-chop/src/sampler12/editor` | Nothing |
| Pictures of four mixing desks | `crates/os-app/assets/analog-console/desk-atlas.png` | Nothing |
| 17 captures of mixing desks and of a tape machine | `crates/os-app/assets/console-captures` | Nothing |
| Preview of ML Patch | `crates/os-app/assets/plugin-picker/ml-patch.png` | Probably drawn by the program itself |
| 5,785 MIDI phrases | `crates/os-app/assets/arranger-midi.zip` | Nothing |
| An icon that the program does not use | `plugins/ml-drums/assets/icon_64_rgba.bin` | Nothing |

## Research and open formats

The turning sound of ML Orbit and the headphone version of the immersive mix use the head model of C. P. Brown and R. O. Duda, *A Structural Model for Binaural Sound Synthesis*, IEEE Transactions on Speech and Audio Processing 6 (1998). Loudness and the immersive master follow the open recommendations ITU-R BS.1770, BS.2076 and BS.2088.

These effects were written for AQUILA after published work: ML Bus Comp after D. Giannoulis, M. Massberg and J. D. Reiss, *Digital Dynamic Range Compressor Design*, JAES 60 (2012); the curves of ML Saturator after J. D. Parker, V. Zavalishin and E. Le Bivic, *Reducing the Aliasing of Nonlinear Waveshaping Using Continuous-Time Convolution*, DAFx-16; ML Low End after E. Larsen and R. M. Aarts, *Audio Bandwidth Extension* (2004); ML Width after R. Orban, *A Rational Technique for Synthesizing Pseudo-Stereo from Monophonic Sources*, JAES 18 (1970); ML Rotor after J. O. Smith, S. Serafin, J. Abel and D. Berners, *Doppler Simulation and the Leslie*, DAFx-02. No code was taken from anyone for them.

AQUILA's six synthesized instruments follow published work too, and hold no code and no recording by others:

- **All six**: E. Brandt, *Hard Sync Without Aliasing*, ICMC 2001; F. Esqueda, S. Bilbao and V. Välimäki, *Aliasing Reduction in Clipped Signals*, IEEE Transactions on Signal Processing (2016); R. A. Valenzuela and A. G. Constantinides, *Digital Signal Processing Schemes for Efficient Interpolation and Decimation*, IEE Proceedings G (1983).
- **ML Analog**: A. Huovilainen, *Non-Linear Digital Implementation of the Moog Ladder Filter*, DAFx-04; V. Zavalishin, *The Art of VA Filter Design* (2012).
- **ML Keys**: T. Shear and M. Wright, *The Electromagnetically Sustained Rhodes Piano*, NIME 2011; M. Muenster, F. Pfeifle, T. Weinrich and M. Keil, *Nonlinearities and Self-Organization in the Sound Production of the Rhodes Piano*, JASA (2014); L. Gabrielli, S. Cantarini, P. Castellini and S. Squartini, *The Rhodes Electric Piano: Analysis and Simulation of the Inharmonic Overtones*, JASA (2020); L. Gabrielli, V. Välimäki, H. Penttinen, S. Squartini and S. Bilbao, *A Digital Waveguide-Based Approach for Clavinet Modeling and Synthesis*, EURASIP Journal on Advances in Signal Processing (2013).
- **ML Organ**: J. Pekonen, T. Pihlajamäki and V. Välimäki, *Computationally Efficient Hammond Organ Synthesis*, DAFx-11; K. J. Werner, W. R. Dunkel and F. G. Germain, *A Computational Model of the Hammond Organ Vibrato/Chorus Using Wave Digital Filters*, DAFx-16; J.-M. Jot and A. Chaigne, *Digital Delay Networks for Designing Artificial Reverberators*, AES Convention 90 (1991).
- **ML Pluck**: D. A. Jaffe and J. O. Smith, *Extensions of the Karplus-Strong Plucked-String Algorithm*, Computer Music Journal (1983); M. Karjalainen, V. Välimäki and T. Tolonen, *Plucked-String Models: From the Karplus-Strong Algorithm to Digital Waveguides and Beyond*, Computer Music Journal (1998); J. Rauhala and V. Välimäki, *Tunable Dispersion Filter Design for Piano Synthesis*, IEEE Signal Processing Letters (2006); J. R. Pierce and S. A. Van Duyne, *A Passive Nonlinear Digital Filter Design Which Facilitates Physics-Based Sound Synthesis of Highly Nonlinear Musical Instruments*, JASA (1997).
- **ML Mallet**: N. H. Fletcher and T. D. Rossing, *The Physics of Musical Instruments* (1998); I. Bork, *Practical Tuning of Xylophone Bars and Resonators*, Applied Acoustics (1995); A. Chaigne and V. Doutaut, *Numerical Simulations of Xylophones*, JASA (1997); W. A. Sethares, *Tuning, Timbre, Spectrum, Scale* (1998); M. V. Mathews and J. O. Smith, *Methods for Synthesizing Very High Q Parametrically Well Behaved Two Pole Filters*, SMAC-03.
- **ML Drum Synth**: K. J. Werner, J. S. Abel and J. O. Smith, *A Physically-Informed, Circuit-Bendable, Digital Model of the Roland TR-808 Bass Drum Circuit*, DAFx-14, and their studies of the same machine's cymbal and cowbell (2014); P. R. Cook, *Physically Informed Sonic Modeling (PhISM): Synthesis of Percussive Sounds*, Computer Music Journal (1997).

## Code libraries

Every library compiled into AQUILA is in the [third-party notices](THIRD-PARTY-NOTICES.txt) with its license.

The vocal chains are AQUILA's own settings for a style, levelled by measurement. The singers' names only help the search: no artist has approved them or taken part.
