// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The factory kits, a line for each sound: its character, level, tune, decay in milliseconds, tone, snap and pan. The
//! tunes of a kit belong together: the kick at 0 is a G, the toms F, C and G, and the snare is in tune with the kick a
//! step below it. The outputs make the kits equally loud, half by a beat and half by single strokes: what is driven gains
//! less where the strokes meet.

use aquila_synths::proof::Presets;

macro_rules! kit {
    (drive $drive:literal accent $accent:literal output $output:literal; $($id:literal $character:ident $level:literal $tune:literal $decay:literal $tone:literal $snap:literal $pan:literal;)*) => { &[
        $(
            (concat!($id, "_character"), stringify!($character)),
            (concat!($id, "_level"), stringify!($level)),
            (concat!($id, "_tune"), stringify!($tune)),
            (concat!($id, "_decay"), concat!($decay, " ms")),
            (concat!($id, "_tone"), stringify!($tone)),
            (concat!($id, "_snap"), stringify!($snap)),
            (concat!($id, "_pan"), stringify!($pan)),
        )*
        ("drive", stringify!($drive)), ("accent", stringify!($accent)), ("output", stringify!($output)),
    ] };
}

pub const KITS: Presets = &[
    ("Default", &[]),
    ("Hip-hop/Long sub", kit! { drive 13 accent 65 output -2.5;
        "kick" Round 88 -2 1900 42 45 0;
        "snare" Hard 76 -1 200 55 60 0;
        "clap" Hard 78 0 300 55 60 0;
        "rim" Round 74 0 50 60 60 15;
        "hat" Round 86 2 45 60 60 8;
        "open_hat" Round 74 2 320 55 50 8;
        "low_tom" Round 78 -2 700 40 40 -25;
        "mid_tom" Round 78 -2 600 40 40 0;
        "high_tom" Round 78 -2 500 40 40 25;
        "cymbal" Round 72 0 1800 60 50 0;
        "cowbell" Round 72 -1 380 45 55 -20;
        "shaker" Round 76 0 90 60 55 -15;
    }),
    ("Hip-hop/Dusty", kit! { drive 28 accent 55 output 0.0;
        "kick" Hard 86 1 260 25 30 0;
        "snare" Hard 86 -3 210 25 70 0;
        "clap" Round 72 -2 240 20 35 0;
        "rim" Hard 74 -2 60 30 50 10;
        "hat" Round 78 -4 70 15 45 5;
        "open_hat" Round 72 -4 280 15 40 5;
        "low_tom" Hard 78 1 420 20 30 -15;
        "mid_tom" Hard 78 1 380 20 30 0;
        "high_tom" Hard 78 1 340 20 30 15;
        "cymbal" Round 72 -4 1400 15 40 0;
        "cowbell" Round 66 -3 260 20 40 -10;
        "shaker" Round 78 -4 120 10 35 -10;
    }),
    ("Hip-hop/Slow and low", kit! { drive 24 accent 60 output -2.0;
        "kick" Round 92 -4 1300 62 35 0;
        "snare" Round 80 -3 330 35 65 0;
        "clap" Round 80 -3 420 35 45 0;
        "rim" Round 78 -5 90 40 50 -15;
        "hat" Round 78 -3 60 40 50 10;
        "open_hat" Round 72 -3 520 35 45 10;
        "low_tom" Round 80 -4 900 45 45 -30;
        "mid_tom" Round 80 -4 800 45 45 0;
        "high_tom" Round 80 -4 700 45 45 30;
        "cymbal" Round 70 -3 2400 35 45 0;
        "cowbell" Round 84 -4 520 55 60 20;
        "shaker" Round 72 -3 140 35 45 -20;
    }),
    ("Trap/Rolling hats", kit! { drive 17 accent 75 output -5.5;
        "kick" Round 90 -1 2600 75 65 0;
        "snare" Hard 82 3 170 75 80 0;
        "clap" Hard 80 2 260 75 75 0;
        "rim" Hard 78 3 35 75 75 -20;
        "hat" Hard 86 4 32 72 75 5;
        "open_hat" Hard 74 3 240 70 65 5;
        "low_tom" Hard 78 -1 560 60 75 -35;
        "mid_tom" Hard 78 -1 500 60 75 0;
        "high_tom" Hard 78 -1 440 60 75 35;
        "cymbal" Hard 72 2 2600 65 60 0;
        "cowbell" Hard 70 1 260 60 65 25;
        "shaker" Hard 94 3 60 75 75 -25;
    }),
    ("Trap/Dark room", kit! { drive 34 accent 65 output -2.5;
        "kick" Round 92 -5 1500 88 40 0;
        "snare" Hard 80 -4 260 35 55 0;
        "clap" Round 82 -5 700 30 60 0;
        "rim" Hard 82 -5 70 40 60 20;
        "hat" Round 84 -2 38 35 60 0;
        "open_hat" Round 74 -2 420 30 40 0;
        "low_tom" Hard 80 -5 800 45 40 -30;
        "mid_tom" Hard 80 -5 700 45 40 0;
        "high_tom" Hard 80 -5 600 45 40 30;
        "cymbal" Round 72 -5 3400 25 40 0;
        "cowbell" Round 80 -7 640 40 65 -25;
        "shaker" Round 74 -4 80 30 60 25;
    }),
    ("House/Four to the floor", kit! { drive 17 accent 60 output -1.5;
        "kick" Hard 86 1 380 45 50 0;
        "snare" Hard 76 2 190 55 55 0;
        "clap" Round 84 1 330 60 55 0;
        "rim" Round 74 1 42 55 60 -15;
        "hat" Hard 78 1 55 55 55 10;
        "open_hat" Hard 82 1 300 58 45 10;
        "low_tom" Hard 78 1 420 40 50 -30;
        "mid_tom" Hard 78 1 360 40 50 0;
        "high_tom" Hard 78 1 320 40 50 30;
        "cymbal" Hard 74 1 1900 60 55 0;
        "cowbell" Round 74 1 330 50 55 -25;
        "shaker" Hard 84 0 90 55 50 -20;
    }),
    ("House/Deep and warm", kit! { drive 15 accent 60 output 0.0;
        "kick" Round 90 0 440 62 30 0;
        "snare" Round 72 1 160 28 30 0;
        "clap" Round 76 -3 400 16 20 0;
        "rim" Round 80 -1 60 28 45 -20;
        "hat" Round 74 -4 70 18 25 12;
        "open_hat" Round 74 -4 400 16 20 12;
        "low_tom" Round 80 0 560 25 25 -25;
        "mid_tom" Round 80 0 500 25 25 0;
        "high_tom" Round 80 0 440 25 25 25;
        "cymbal" Round 66 -4 2200 15 20 0;
        "cowbell" Round 64 0 380 12 25 -25;
        "shaker" Round 84 -4 130 25 25 -18;
    }),
    ("House/Basement", kit! { drive 42 accent 60 output -2.5;
        "kick" Hard 88 -1 460 60 40 0;
        "snare" Hard 74 0 240 45 75 0;
        "clap" Round 88 0 520 55 70 0;
        "rim" Hard 82 0 45 55 65 20;
        "hat" Round 74 0 60 60 55 0;
        "open_hat" Round 74 0 520 60 45 0;
        "low_tom" Round 86 -1 560 60 65 -20;
        "mid_tom" Round 86 -1 480 60 65 0;
        "high_tom" Round 86 -1 420 60 65 20;
        "cymbal" Round 68 0 2300 55 45 0;
        "cowbell" Round 80 -1 420 60 65 -20;
        "shaker" Round 74 0 110 55 50 15;
    }),
    ("House/Sunday morning", kit! { drive 4 accent 70 output 2.0;
        "kick" Round 84 3 260 40 30 0;
        "snare" Round 76 4 110 55 30 0;
        "clap" Round 72 3 200 65 25 0;
        "rim" Round 82 3 35 65 40 -25;
        "hat" Hard 72 5 40 65 35 15;
        "open_hat" Hard 72 5 220 62 30 15;
        "low_tom" Round 78 5 380 35 35 -40;
        "mid_tom" Round 78 5 340 35 35 0;
        "high_tom" Round 78 5 300 35 35 40;
        "cymbal" Hard 64 4 2600 70 20 0;
        "cowbell" Round 62 5 220 40 35 30;
        "shaker" Round 88 2 150 60 25 -20;
    }),
    ("Techno/Warehouse", kit! { drive 42 accent 55 output -3.0;
        "kick" Hard 90 -1 520 70 45 0;
        "snare" Hard 76 -2 260 40 60 0;
        "clap" Hard 78 -2 900 45 45 0;
        "rim" Hard 80 -1 70 50 60 25;
        "hat" Hard 70 -1 45 48 60 0;
        "open_hat" Hard 70 -1 260 45 40 0;
        "low_tom" Hard 80 -1 520 55 45 -35;
        "mid_tom" Hard 80 -1 460 55 45 0;
        "high_tom" Hard 80 -1 400 55 45 35;
        "cymbal" Hard 66 -2 3200 45 35 0;
        "cowbell" Hard 72 -3 500 45 50 -30;
        "shaker" Hard 72 -2 80 45 50 20;
    }),
    ("Techno/Concrete", kit! { drive 75 accent 50 output -3.0;
        "kick" Hard 92 0 420 100 75 0;
        "snare" Hard 76 1 180 70 85 0;
        "clap" Hard 84 -1 260 75 85 0;
        "rim" Hard 84 2 60 85 90 -15;
        "hat" Hard 70 0 50 60 80 0;
        "open_hat" Hard 68 0 300 58 60 0;
        "low_tom" Hard 86 0 400 90 85 -25;
        "mid_tom" Hard 86 0 360 90 85 0;
        "high_tom" Hard 86 0 320 90 85 25;
        "cymbal" Hard 68 0 2400 55 70 0;
        "cowbell" Hard 78 -1 340 75 75 15;
        "shaker" Hard 80 0 70 60 70 0;
    }),
    ("Techno/Small parts", kit! { drive 6 accent 70 output 1.0;
        "kick" Hard 84 4 160 30 30 0;
        "snare" Round 78 8 60 70 50 0;
        "clap" Hard 72 5 110 70 90 0;
        "rim" Round 84 5 18 80 70 -35;
        "hat" Hard 76 8 20 75 70 20;
        "open_hat" Hard 72 7 110 75 55 20;
        "low_tom" Round 80 7 180 40 75 -45;
        "mid_tom" Round 80 7 160 40 75 5;
        "high_tom" Round 80 7 140 40 75 45;
        "cymbal" Hard 64 6 700 80 50 -10;
        "cowbell" Round 78 9 90 60 80 35;
        "shaker" Hard 98 5 45 75 75 -40;
    }),
    ("Techno/Rolling toms", kit! { drive 26 accent 75 output -1.0;
        "kick" Hard 86 -2 540 35 25 0;
        "snare" Round 68 -1 120 50 40 0;
        "clap" Round 72 -1 300 40 40 0;
        "rim" Hard 82 1 40 60 55 25;
        "hat" Hard 74 0 40 55 45 -10;
        "open_hat" Hard 76 0 220 52 35 -10;
        "low_tom" Hard 90 -2 620 35 45 -40;
        "mid_tom" Hard 90 -2 520 35 45 5;
        "high_tom" Hard 90 -2 420 35 45 40;
        "cymbal" Round 66 0 2200 60 30 0;
        "cowbell" Round 68 -2 260 35 50 30;
        "shaker" Hard 78 0 75 50 45 -30;
    }),
    ("Electro/Machine funk", kit! { drive 20 accent 60 output -0.5;
        "kick" Round 90 1 340 72 85 0;
        "snare" Round 86 2 170 78 82 0;
        "clap" Round 84 1 240 68 75 0;
        "rim" Round 82 2 35 75 75 -20;
        "hat" Round 82 2 38 72 72 10;
        "open_hat" Round 80 2 300 68 60 10;
        "low_tom" Round 86 1 420 65 90 -40;
        "mid_tom" Round 86 1 370 65 90 0;
        "high_tom" Round 86 1 320 65 90 40;
        "cymbal" Round 72 1 1400 68 62 0;
        "cowbell" Round 92 1 340 64 70 20;
        "shaker" Round 84 1 65 70 70 -20;
    }),
    ("Electro/Laser toms", kit! { drive 14 accent 60 output -1.0;
        "kick" Round 88 2 420 70 100 0;
        "snare" Hard 80 3 140 80 55 0;
        "clap" Round 80 4 260 75 80 0;
        "rim" Round 80 7 30 90 80 30;
        "hat" Round 78 6 40 75 70 -10;
        "open_hat" Round 78 6 360 72 60 -10;
        "low_tom" Hard 88 7 560 60 100 -45;
        "mid_tom" Hard 88 7 500 60 100 0;
        "high_tom" Hard 88 7 440 60 100 45;
        "cymbal" Round 70 6 1600 80 55 0;
        "cowbell" Hard 80 4 420 70 60 -30;
        "shaker" Hard 94 6 55 80 70 20;
    }),
    ("Pop/Eighties", kit! { drive 11 accent 65 output -2.0;
        "kick" Hard 84 2 340 35 60 0;
        "snare" Hard 80 -1 620 50 75 0;
        "clap" Round 82 0 800 55 60 0;
        "rim" Hard 78 2 80 60 60 -20;
        "hat" Hard 76 2 60 60 55 15;
        "open_hat" Hard 76 2 500 60 50 15;
        "low_tom" Hard 88 2 900 45 75 -50;
        "mid_tom" Hard 88 2 800 45 75 0;
        "high_tom" Hard 88 2 700 45 75 50;
        "cymbal" Hard 78 1 4200 60 65 0;
        "cowbell" Hard 72 2 300 55 60 -30;
        "shaker" Round 70 1 100 60 45 -15;
    }),
    ("Pop/Clean and tight", kit! { drive 2 accent 65 output -1.5;
        "kick" Hard 86 2 230 45 65 0;
        "snare" Hard 84 3 150 65 70 0;
        "clap" Hard 78 1 190 65 65 0;
        "rim" Round 76 2 35 65 65 -15;
        "hat" Hard 76 3 38 62 55 12;
        "open_hat" Hard 74 3 260 62 45 12;
        "low_tom" Hard 78 2 360 40 55 -30;
        "mid_tom" Hard 78 2 320 40 55 0;
        "high_tom" Hard 78 2 280 40 55 30;
        "cymbal" Hard 72 3 2600 65 55 0;
        "cowbell" Round 70 2 240 50 55 25;
        "shaker" Round 84 3 75 65 50 -20;
    }),
    ("Pop/Ballad", kit! { drive 2 accent 80 output 0.5;
        "kick" Round 84 0 500 25 15 0;
        "snare" Round 80 -2 520 30 40 0;
        "clap" Round 66 -3 700 25 20 0;
        "rim" Round 84 -1 90 40 30 -10;
        "hat" Round 68 0 60 45 20 15;
        "open_hat" Hard 66 0 520 50 15 15;
        "low_tom" Round 86 -2 1300 25 25 -35;
        "mid_tom" Round 86 -2 1100 25 25 0;
        "high_tom" Round 86 -2 900 25 25 35;
        "cymbal" Hard 70 -2 5200 45 10 0;
        "cowbell" Round 60 -2 500 20 25 -20;
        "shaker" Round 78 0 170 50 15 -20;
    }),
    ("Breaks/Fast and bright", kit! { drive 31 accent 70 output -1.0;
        "kick" Hard 86 4 190 55 75 0;
        "snare" Hard 86 3 210 70 80 0;
        "clap" Hard 72 4 160 70 70 0;
        "rim" Hard 78 5 30 70 75 -20;
        "hat" Hard 78 3 48 60 65 10;
        "open_hat" Hard 76 3 300 60 55 10;
        "low_tom" Hard 80 4 340 50 70 -30;
        "mid_tom" Hard 80 4 300 50 70 0;
        "high_tom" Hard 80 4 260 50 70 30;
        "cymbal" Hard 78 2 2800 62 60 0;
        "cowbell" Hard 68 4 200 60 65 25;
        "shaker" Hard 86 2 60 62 65 -15;
    }),
    ("Breaks/Up a fourth", kit! { drive 47 accent 60 output -1.5;
        "kick" Hard 84 5 240 20 40 0;
        "snare" Round 84 6 190 45 85 0;
        "clap" Round 72 5 220 40 60 0;
        "rim" Hard 84 6 55 45 70 15;
        "hat" Round 70 4 80 35 50 -8;
        "open_hat" Round 68 4 380 35 45 -8;
        "low_tom" Hard 84 5 460 30 60 -25;
        "mid_tom" Hard 84 5 420 30 60 0;
        "high_tom" Hard 84 5 380 30 60 25;
        "cymbal" Round 66 4 2600 35 50 0;
        "cowbell" Round 74 6 300 40 60 -20;
        "shaker" Round 80 4 110 35 55 20;
    }),
    ("Lo-fi/Bedroom", kit! { drive 26 accent 60 output 1.5;
        "kick" Round 88 1 300 70 30 0;
        "snare" Round 82 -2 170 10 50 0;
        "clap" Round 72 -4 260 5 30 0;
        "rim" Hard 82 -4 70 10 35 -10;
        "hat" Round 78 -7 55 5 30 5;
        "open_hat" Round 70 -7 240 5 25 5;
        "low_tom" Round 80 -1 420 15 25 -15;
        "mid_tom" Round 80 -1 380 15 25 0;
        "high_tom" Round 80 -1 340 15 25 15;
        "cymbal" Round 66 -7 1200 5 25 0;
        "cowbell" Round 64 -5 240 10 30 10;
        "shaker" Round 84 -8 130 5 20 -5;
    }),
    ("Lo-fi/Paper and tin", kit! { drive 17 accent 60 output 2.0;
        "kick" Hard 80 9 110 10 20 0;
        "snare" Round 82 10 90 80 75 0;
        "clap" Hard 72 9 130 90 80 0;
        "rim" Hard 84 10 40 90 60 20;
        "hat" Hard 78 10 35 85 45 -10;
        "open_hat" Hard 72 10 180 85 40 -10;
        "low_tom" Hard 80 9 200 15 35 -30;
        "mid_tom" Hard 80 9 180 15 35 0;
        "high_tom" Hard 80 9 160 15 35 30;
        "cymbal" Hard 70 10 900 85 35 0;
        "cowbell" Hard 78 8 200 80 50 -25;
        "shaker" Hard 94 9 90 85 40 15;
    }),
    ("Dirty/Broken speaker", kit! { drive 100 accent 40 output -2.5;
        "kick" Round 96 -2 700 100 60 0;
        "snare" Hard 82 -4 300 60 90 0;
        "clap" Hard 84 -4 420 60 70 0;
        "rim" Hard 84 -6 90 60 70 0;
        "hat" Hard 60 -5 70 45 60 0;
        "open_hat" Hard 58 -5 420 45 55 0;
        "low_tom" Hard 86 -2 640 80 70 -10;
        "mid_tom" Hard 86 -2 580 80 70 0;
        "high_tom" Hard 86 -2 520 80 70 10;
        "cymbal" Hard 58 -6 2400 40 50 0;
        "cowbell" Hard 72 -5 520 60 60 0;
        "shaker" Hard 70 -6 120 45 50 0;
    }),
    ("Dirty/Metal shop", kit! { drive 62 accent 55 output -2.0;
        "kick" Hard 90 -3 360 100 100 0;
        "snare" Hard 84 5 120 85 45 0;
        "clap" Hard 78 -7 240 80 85 0;
        "rim" Hard 78 -9 220 80 90 20;
        "hat" Hard 66 -10 60 60 85 -10;
        "open_hat" Hard 64 -10 600 55 70 -10;
        "low_tom" Hard 88 4 340 100 100 -35;
        "mid_tom" Hard 88 4 300 100 100 0;
        "high_tom" Hard 88 4 260 100 100 35;
        "cymbal" Hard 68 -12 4500 30 80 0;
        "cowbell" Hard 78 -9 1200 80 75 -25;
        "shaker" Hard 82 -10 90 60 80 30;
    }),
    ("Percussion/Small hours", kit! { drive 6 accent 90 output 2.5;
        "kick" Round 78 5 320 20 20 0;
        "snare" Round 80 9 120 30 15 10;
        "clap" Round 76 5 160 40 80 0;
        "rim" Round 88 -2 70 70 55 -30;
        "hat" Round 70 6 35 45 40 20;
        "open_hat" Round 66 6 260 45 35 20;
        "low_tom" Round 92 5 300 25 80 -35;
        "mid_tom" Round 92 5 260 25 80 10;
        "high_tom" Round 92 5 220 25 80 40;
        "cymbal" Round 60 5 1200 70 30 0;
        "cowbell" Round 80 6 300 35 45 30;
        "shaker" Round 90 0 150 45 35 -25;
    }),
    ("Percussion/Carnival", kit! { drive 15 accent 70 output 1.0;
        "kick" Round 86 3 220 66 60 0;
        "snare" Round 86 9 110 60 80 0;
        "clap" Round 80 5 140 55 90 0;
        "rim" Hard 88 4 60 70 60 -25;
        "hat" Round 80 6 32 78 72 15;
        "open_hat" Round 76 6 200 74 55 15;
        "low_tom" Round 92 3 380 45 90 -40;
        "mid_tom" Round 92 3 340 45 90 0;
        "high_tom" Round 92 3 300 45 90 40;
        "cymbal" Hard 70 3 1800 62 50 0;
        "cowbell" Hard 90 3 240 55 60 30;
        "shaker" Hard 92 3 80 60 55 -30;
    }),
    ("Soft/Cotton", kit! { drive 0 accent 75 output 2.5;
        "kick" Round 84 -1 350 5 5 0;
        "snare" Round 70 -4 260 10 12 0;
        "clap" Round 66 -5 480 5 5 0;
        "rim" Round 78 -6 60 15 15 -15;
        "hat" Round 70 -5 75 10 5 10;
        "open_hat" Round 66 -5 500 10 5 10;
        "low_tom" Round 84 -1 800 5 8 -30;
        "mid_tom" Round 84 -1 700 5 8 0;
        "high_tom" Round 84 -1 600 5 8 30;
        "cymbal" Round 62 -5 3000 10 0 0;
        "cowbell" Round 64 -8 420 0 10 -20;
        "shaker" Round 80 -6 190 10 5 20;
    }),
];
