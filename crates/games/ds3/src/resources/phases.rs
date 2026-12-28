//! The phases of the bosses, read from the battle scripts and events of the
//! game: what they wait for and which effect they look for afterwards. Below
//! the health they ask for, the game plays the change by itself. Cinder's forms
//! are from SilkySouls3.
use {
    std::time::Duration,
    veyveytool_game::phases::{Boss, Phase, Step::*, To::*},
};

pub const CINDER: u32 = 4100800;
/// Which number of his script counts towards the next form.
const FORM_COUNT: u8 = 2;
/// Time for the events to see that one demon is down before the other.
const ONE_DOWN: Duration = Duration::from_millis(500);

const VORDT: u32 = 3000800;
const DANCER: u32 = 3000899;
const OCEIROS: u32 = 3000830;
const DRAGONSLAYER_ARMOUR: u32 = 3010800;
const KING_OF_THE_STORM: u32 = 3200850;
const NAMELESS_KING: u32 = 3200851;
const ABYSS_WATCHER: u32 = 3300801;
const CRYSTAL_SAGE: u32 = 3300850;
const LORIAN_ALONE: u32 = 3410832;
const LOTHRIC: u32 = 3410830;
const LORIAN: u32 = 3410831;
const ARCHDEACON: u32 = 3500800;
const PONTIFF: u32 = 3700850;
const ALDRICH: u32 = 3700800;
const OLD_DEMON_KING: u32 = 3800830;
const YHORM: u32 = 3900800;
const IUDEX_GUNDYR: u32 = 4000800;
const CHAMPION_GUNDYR: u32 = 4000830;
const FRIEDE: u32 = 4500801;
const FRIEDE_REVIVED: u32 = 4500800;
/// Has the health of both.
const ARIANDEL: u32 = 4500802;
const GREATWOLF: u32 = 4500861;
const DEMON_IN_PAIN: u32 = 5000801;
const DEMON_FROM_BELOW: u32 = 5000802;
const MIDIR: u32 = 5100850;
const GAEL: u32 = 5110801;
/// Has the health of both from the start.
const GAEL_STANDING: u32 = 5110800;

const P1: Phase = Phase::new("Phase 1");
const P2: Phase = Phase::new("Phase 2");
const P3: Phase = Phase::new("Phase 3");

pub static BOSSES: &[Boss] = &[
    Boss {
        bodies: &[CINDER],
        phases: &[
            Phase::new("Sword")
                .form()
                .by(&[Play(20000), Number(FORM_COUNT, 0.)]),
            Phase::new("Lance")
                .form()
                .effects(&[5404])
                .by(&[Play(20001), Number(FORM_COUNT, 0.)]),
            Phase::new("Curved sword")
                .form()
                .effects(&[5405])
                .by(&[Play(20002), Number(FORM_COUNT, 0.)]),
            Phase::new("Staff")
                .form()
                .effects(&[5407])
                .by(&[Play(20004), Number(FORM_COUNT, 0.)]),
            Phase::new("Gwyn")
                .effects(&[5408])
                .by(&[Health(Share(0.05))])
                .on_hit(),
        ],
    },
    Boss {
        bodies: &[IUDEX_GUNDYR],
        phases: &[
            P1,
            // No script or event says when.
            P2.effects(&[5404]).by(&[Health(Share(0.5))]).assumed(),
        ],
    },
    Boss {
        bodies: &[VORDT],
        phases: &[P1, P2.effects(&[11923]).by(&[Health(Share(0.6))])],
    },
    Boss {
        bodies: &[DANCER],
        phases: &[P1, P2.effects(&[5404]).by(&[Health(Share(0.6))])],
    },
    Boss {
        bodies: &[OCEIROS],
        phases: &[P1, P2.effects(&[5404]).by(&[Health(Share(0.7))])],
    },
    Boss {
        bodies: &[DRAGONSLAYER_ARMOUR],
        phases: &[P1, P2.effects(&[11300]).by(&[Health(Share(0.7))])],
    },
    Boss {
        bodies: &[KING_OF_THE_STORM, NAMELESS_KING],
        phases: &[
            P1.body(&[KING_OF_THE_STORM]),
            P2.body(&[NAMELESS_KING])
                .from(KING_OF_THE_STORM, &[Health(Share(0.01))]),
        ],
    },
    Boss {
        bodies: &[ABYSS_WATCHER],
        phases: &[
            P1,
            Phase::new("Second watcher")
                .below(0.8)
                .by(&[Health(Share(0.8))]),
            Phase::new("Third watcher")
                .below(0.6)
                .by(&[Health(Share(0.6))]),
            P2.effects(&[5404]).by(&[Health(Points(0))]),
        ],
    },
    Boss {
        bodies: &[CRYSTAL_SAGE],
        phases: &[P1, P2.effects(&[5020]).by(&[Health(Share(0.6))])],
    },
    Boss {
        bodies: &[LORIAN_ALONE, LORIAN, LOTHRIC],
        phases: &[
            P1.body(&[LORIAN_ALONE]),
            P2.body(&[LORIAN, LOTHRIC])
                .from(LORIAN_ALONE, &[Health(Share(0.009))]),
        ],
    },
    Boss {
        bodies: &[ARCHDEACON],
        phases: &[P1, P2.below(0.65).by(&[Health(Share(0.65))])],
    },
    Boss {
        bodies: &[PONTIFF],
        phases: &[P1, P2.effects(&[5020]).by(&[Health(Share(0.6))])],
    },
    Boss {
        bodies: &[ALDRICH],
        phases: &[P1, P2.effects(&[10930]).by(&[Health(Share(0.6))])],
    },
    Boss {
        bodies: &[OLD_DEMON_KING],
        phases: &[
            P1,
            P2.effects(&[5020]).by(&[Health(Share(0.7))]),
            P3.effects(&[5404]).by(&[Health(Share(0.15))]),
        ],
    },
    Boss {
        bodies: &[YHORM],
        phases: &[P1, P2.effects(&[5404]).by(&[Health(Share(0.6))])],
    },
    Boss {
        bodies: &[CHAMPION_GUNDYR],
        phases: &[P1, P2.effects(&[11280]).by(&[Health(Share(0.6))])],
    },
    Boss {
        bodies: &[FRIEDE, ARIANDEL, FRIEDE_REVIVED],
        phases: &[
            P1.body(&[FRIEDE]),
            P2.body(&[ARIANDEL, FRIEDE_REVIVED])
                .from(FRIEDE, &[Health(Points(0))]),
            // Which effect stays on her is a guess from her script.
            P3.body(&[FRIEDE_REVIVED])
                .effects(&[5404])
                .from(ARIANDEL, &[Health(Points(0))])
                .from(FRIEDE_REVIVED, &[At(ARIANDEL, &[Health(Points(0))])])
                .assumed(),
        ],
    },
    Boss {
        bodies: &[GREATWOLF],
        phases: &[P1, P2.effects(&[13105]).by(&[Health(Share(0.6))])],
    },
    Boss {
        // Whichever is left with 1 point becomes the prince.
        bodies: &[DEMON_IN_PAIN, DEMON_FROM_BELOW],
        phases: &[
            P1,
            P2.effects(&[5404])
                .from(
                    DEMON_IN_PAIN,
                    &[
                        At(DEMON_FROM_BELOW, &[Health(Points(1))]),
                        Wait(ONE_DOWN),
                        Health(Points(1)),
                    ],
                )
                .from(
                    DEMON_FROM_BELOW,
                    &[
                        At(DEMON_IN_PAIN, &[Health(Points(1))]),
                        Wait(ONE_DOWN),
                        Health(Points(1)),
                    ],
                )
                .assumed(),
            P3.effects(&[5022]).by(&[Health(Share(0.65))]).assumed(),
        ],
    },
    Boss {
        bodies: &[MIDIR],
        phases: &[P1, P2.effects(&[16581]).by(&[Health(Share(0.499))])],
    },
    Boss {
        bodies: &[GAEL, GAEL_STANDING],
        phases: &[
            P1.body(&[GAEL]),
            P2.body(&[GAEL_STANDING])
                .from(GAEL, &[At(GAEL_STANDING, &[Health(Share(0.649))])]),
            P3.body(&[GAEL_STANDING])
                .effects(&[16207])
                .from(GAEL_STANDING, &[Health(Share(0.42))]),
        ],
    },
];
