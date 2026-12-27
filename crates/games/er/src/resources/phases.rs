//! The phases of the bosses. What begins them and what marks them is from
//! TarnishedTool, compared with the scripts and events of the game.
//!
//! The shares are a bit off the round numbers where the game asks for less
//! than that, or where it would play the change a second time.
use {
    super::entity_ids::*,
    std::time::Duration,
    veyveytool_game::phases::{Boss, Phase, Step::*, To::*},
};

const P1: Phase = Phase::new("Phase 1");
const P1_5: Phase = Phase::new("Phase 1.5");
const P2: Phase = Phase::new("Phase 2");
const P2_5: Phase = Phase::new("Phase 2.5");
const P3: Phase = Phase::new("Phase 3");
const P3_5: Phase = Phase::new("Phase 3.5");
const P4: Phase = Phase::new("Phase 4");

pub static BOSSES: &[Boss] = &[
    Boss {
        bodies: &[MARGIT_BOSS],
        phases: &[
            P1,
            P2.effects(&[16200])
                .by(&[Health(Share(0.6501)), Play(3026)]),
        ],
    },
    Boss {
        bodies: &[GODRICK],
        phases: &[
            P1,
            P2.effects(&[14750]).by(&[Health(Share(0.6)), Play(20010)]),
        ],
    },
    Boss {
        bodies: &[RADAHN],
        phases: &[
            P1,
            P1_5.effects(&[13903]).by(&[Health(Share(0.8)), Act(10)]),
            P2.effects(&[13904]).by(&[
                Health(Share(0.5)),
                AddEffect(13902),
                CoolDown(3035),
                Play(3035),
            ]),
        ],
    },
    Boss {
        bodies: &[RENNALA_P1, RENNALA_P2],
        phases: &[
            P1.body(&[RENNALA_P1]),
            P2.body(&[RENNALA_P2])
                .from(RENNALA_P1, &[Health(Points(0))]),
            P2_5.body(&[RENNALA_P2])
                .effects(&[13020])
                .from(RENNALA_P2, &[Health(Share(0.6))]),
        ],
    },
    Boss {
        bodies: &[LORETTA_MANOR, LORETTA_HALIGTREE],
        phases: &[P1, P2.effects(&[13802]).by(&[Health(Share(0.499))])],
    },
    Boss {
        bodies: &[DTS_BOSS],
        phases: &[
            P1,
            P2.effects(&[13708]).by(&[
                Health(Share(0.6)),
                ClearEffect(13707),
                AddEffect(13708),
                AddEffect(13700),
                Play(3027),
            ]),
        ],
    },
    Boss {
        bodies: &[MORGOTT],
        phases: &[
            P1,
            P2.effects(&[16208]).by(&[Health(Share(0.6)), Play(3024)]),
        ],
    },
    Boss {
        bodies: &[GODFREY, HOARAH_LOUX],
        phases: &[
            P1.body(&[GODFREY]),
            P1_5.body(&[GODFREY]).effects(&[12290]).from(
                GODFREY,
                &[
                    AddEffect(12290),
                    HealthWith(Share(0.5), HOARAH_LOUX),
                    Play(3019),
                ],
            ),
            P2.body(&[HOARAH_LOUX])
                .from(GODFREY, &[HealthWith(Points(1), HOARAH_LOUX)]),
            P2_5.body(&[HOARAH_LOUX]).effects(&[12290]).from(
                HOARAH_LOUX,
                &[AddEffect(12290), Health(Share(0.3)), Play(3022)],
            ),
        ],
    },
    Boss {
        bodies: &[NIALL],
        phases: &[
            P1,
            P2.effects(&[11136])
                .by(&[Health(Share(0.6)), Play(3021), AddEffect(11136)]),
        ],
    },
    Boss {
        bodies: &[FIRE_GIANT_P1, FIRE_GIANT_P2],
        phases: &[
            P1.body(&[FIRE_GIANT_P1]),
            P1_5.body(&[FIRE_GIANT_P1]).effects(&[12705]).from(
                FIRE_GIANT_P1,
                &[
                    AddEffect(12752),
                    Play(20010),
                    HealthWith(Share(0.903), FIRE_GIANT_P2),
                ],
            ),
            P2.body(&[FIRE_GIANT_P2]).from(
                FIRE_GIANT_P1,
                &[HealthWith(Points(0), FIRE_GIANT_P2), Aim(FIRE_GIANT_P2)],
            ),
        ],
    },
    Boss {
        bodies: &[CLERGYMAN, MALIKETH],
        phases: &[
            P1.body(&[CLERGYMAN]),
            P2.body(&[MALIKETH]).from(
                CLERGYMAN,
                &[
                    Play(6000),
                    Health(Share(0.55)),
                    At(MALIKETH, &[Health(Share(0.55))]),
                    Aim(MALIKETH),
                ],
            ),
        ],
    },
    Boss {
        bodies: &[MOHG_LOB],
        phases: &[P1, P2.effects(&[10648]).by(&[Health(Share(0.499))])],
    },
    Boss {
        bodies: &[FORTISSAX],
        phases: &[P1, P2.below(0.6).by(&[Health(Share(0.599))])],
    },
    Boss {
        bodies: &[ASTEL],
        phases: &[P1, P2.effects(&[16744]).by(&[Health(Share(0.599))])],
    },
    Boss {
        bodies: &[NOBLE_MANOR],
        phases: &[
            P1,
            P2.effects(&[15501])
                .by(&[Health(Share(0.599)), AddEffect(15501), Act(15)]),
        ],
    },
    Boss {
        bodies: &[NOBLE_DUO],
        phases: &[
            P1,
            P2.effects(&[15501])
                .by(&[HealthWith(Share(0.599), DUO), AddEffect(15501), Act(15)]),
        ],
    },
    Boss {
        bodies: &[APOSTLE_DUO],
        phases: &[
            P1,
            P2.effects(&[15451])
                .by(&[HealthWith(Share(0.599), DUO), AddEffect(15451), Act(11)]),
        ],
    },
    Boss {
        bodies: &[PLACIDUSAX],
        phases: &[
            P1,
            P2.effects(&[16890, 16891, 16892]).by(&[
                AddEffect(16890),
                Health(Share(0.649)),
                Play(3032),
            ]),
            P3.effects(&[16891, 16892]).by(&[
                AddEffect(16890),
                AddEffect(16891),
                Health(Share(0.449)),
                CoolDown(3034),
                Wait(Duration::from_millis(100)),
                Play(3034),
            ]),
            P4.effects(&[16892]).by(&[
                AddEffect(5400),
                AddEffect(16890),
                AddEffect(16891),
                AddEffect(16892),
                Health(Share(0.299)),
                CoolDown(3034),
                CoolDown(20015),
                Wait(Duration::from_millis(100)),
                Play(20015),
            ]),
        ],
    },
    Boss {
        bodies: &[GOD_SERPENT, RYKARD],
        phases: &[
            P1.body(&[GOD_SERPENT]),
            P2.body(&[RYKARD])
                .from(GOD_SERPENT, &[Health(Share(0.01)), Aim(RYKARD)]),
            P2_5.body(&[RYKARD])
                .below(0.5)
                .from(RYKARD, &[Health(Share(0.5))]),
        ],
    },
    Boss {
        bodies: &[MALENIA],
        phases: &[
            P1,
            P2.effects(&[18016]).by(&[
                Health(Points(1)),
                Wait(Duration::from_millis(17)),
                Bullet {
                    point: 290,
                    behavior: 301110900,
                },
            ]),
        ],
    },
    Boss {
        bodies: &[RADAGON],
        phases: &[
            P1,
            P2.effects(&[18582, 18583]).by(&[Health(Share(0.7))]),
            P3.effects(&[18583]).by(&[Health(Share(0.4))]),
        ],
    },
    Boss {
        bodies: &[ELDEN_BEAST],
        phases: &[
            P1,
            P2.effects(&[18603, 18604, 18605]).by(&[Health(Share(0.8))]),
            P3.effects(&[18604, 18605]).by(&[Health(Share(0.5))]),
            P4.effects(&[18605]).by(&[Health(Share(0.3))]),
        ],
    },
    // Shadow of the Erdtree
    Boss {
        bodies: &[DANCING_LION],
        phases: &[
            P1,
            P2.effects(&[20011245])
                .by(&[Health(Share(0.7001)), Play(20002)]),
        ],
    },
    Boss {
        bodies: &[RELLANA],
        phases: &[
            P1,
            P1_5.below(0.72)
                .by(&[Health(Share(0.72)), CoolDown(3030), Play(3030)]),
            P2.effects(&[20012001])
                .by(&[Health(Share(0.5501)), CoolDown(3024), Play(3024)]),
        ],
    },
    Boss {
        bodies: &[GAIUS],
        phases: &[
            P1,
            P2.effects(&[10010000]).by(&[Health(Share(0.6)), Act(10)]),
        ],
    },
    Boss {
        bodies: &[
            SCADUTREE_P1,
            SCADUTREE_P1_HEALTH,
            SCADUTREE_P2,
            SCADUTREE_P2_HEALTH,
            SCADUTREE_P3,
            SCADUTREE_P3_HEALTH,
        ],
        phases: &[
            P1.body(&[SCADUTREE_P1, SCADUTREE_P1_HEALTH]),
            P1_5.body(&[SCADUTREE_P1, SCADUTREE_P1_HEALTH])
                .below(0.6)
                .from(
                    SCADUTREE_P1,
                    &[
                        Health(Share(0.6)),
                        At(SCADUTREE_P1_HEALTH, &[Health(Share(0.6))]),
                        Act(16),
                    ],
                ),
            P2.body(&[SCADUTREE_P2, SCADUTREE_P2_HEALTH]).from(
                SCADUTREE_P1,
                &[
                    Health(Points(1)),
                    At(SCADUTREE_P1_HEALTH, &[Health(Points(0))]),
                ],
            ),
            P3.body(&[SCADUTREE_P3, SCADUTREE_P3_HEALTH])
                .from(
                    SCADUTREE_P2,
                    &[
                        Health(Points(1)),
                        At(SCADUTREE_P2_HEALTH, &[Health(Points(0))]),
                    ],
                )
                .from(SCADUTREE_P1, SCADUTREE_P1_TO_P3),
            P3_5.body(&[SCADUTREE_P3, SCADUTREE_P3_HEALTH])
                .below(0.4001)
                .from(
                    SCADUTREE_P3,
                    &[
                        Health(Share(0.4001)),
                        At(SCADUTREE_P3_HEALTH, &[Health(Share(0.4001))]),
                        Act(19),
                    ],
                ),
        ],
    },
    Boss {
        bodies: &[PUTRESCENT_KNIGHT],
        phases: &[
            P1,
            P2.effects(&[20010050]).by(&[
                Health(Share(0.6501)),
                // The same its own script does.
                IfFar {
                    from: 10.,
                    then: &[CoolDown(3028), Play(3028)],
                    otherwise: &[
                        CoolDown(3012),
                        Play(3012),
                        Wait(Duration::from_millis(3666)),
                        CoolDown(3028),
                        Play(3028),
                    ],
                },
            ]),
        ],
    },
    Boss {
        bodies: &[MIDRA_P1, MIDRA_P2],
        phases: &[
            P1.body(&[MIDRA_P1]),
            P2.body(&[MIDRA_P2]).from(MIDRA_P1, &[Health(Points(0))]),
            P2_5.body(&[MIDRA_P2]).effects(&[20010262]).from(
                MIDRA_P2,
                &[Health(Share(0.7001)), CoolDown(3020), Play(3020)],
            ),
        ],
    },
    Boss {
        bodies: &[ROMINA],
        phases: &[
            P1,
            P2.effects(&[10010050])
                .by(&[Health(Share(0.6001)), CoolDown(3018), Play(3018)]),
        ],
    },
    Boss {
        bodies: &[METYR],
        phases: &[
            P1,
            P2.effects(&[20010890])
                .by(&[Health(Share(0.6001)), Play(3031)]),
        ],
    },
    Boss {
        bodies: &[MESSMER_P1, MESSMER_P2],
        phases: &[
            P1.body(&[MESSMER_P1]),
            P2.body(&[MESSMER_P2]).from(
                MESSMER_P1,
                &[Health(Share(0.5)), At(MESSMER_P2, &[Health(Share(0.5))])],
            ),
        ],
    },
    Boss {
        bodies: &[CONSORT_P1, CONSORT_P2],
        phases: &[
            P1.body(&[CONSORT_P1]),
            P2.body(&[CONSORT_P2]).from(
                CONSORT_P1,
                &[Health(Share(0.65)), At(CONSORT_P2, &[Health(Share(0.65))])],
            ),
            Phase::new("Phase 2, 50%")
                .body(&[CONSORT_P2])
                .below(0.5)
                .from(CONSORT_P2, &[Health(Share(0.5)), Act(20)]),
            Phase::new("Phase 2, 25%")
                .body(&[CONSORT_P2])
                .effects(&[20011573])
                .from(
                    CONSORT_P2,
                    &[Health(Share(0.25)), CoolDown(3021), Play(3021)],
                ),
        ],
    },
    Boss {
        bodies: &[BAYLE],
        phases: &[
            P1,
            P2.effects(&[20010826]).by(&[Health(Share(0.65)), Act(22)]),
        ],
    },
];

/// Skips the second body. With 1 point left the events don't begin the second
/// phase too early, and it ends as a riposte or by an animation.
const SCADUTREE_P1_TO_P3: &[veyveytool_game::phases::Step] = &[
    Health(Points(1)),
    At(SCADUTREE_P1_HEALTH, &[Health(Points(1))]),
    Play(20004),
    IfPlays {
        animation: 11060,
        within: Duration::from_millis(5400),
        then: &[
            Wait(Duration::from_millis(180)),
            Health(Points(0)),
            At(SCADUTREE_P1_HEALTH, &[Health(Points(0))]),
            Wait(Duration::from_millis(160)),
            At(SCADUTREE_P2, &[Health(Points(0))]),
            At(SCADUTREE_P2_HEALTH, &[Health(Points(0))]),
            At(SCADUTREE_P3, &[Health(Share(0.7))]),
            At(SCADUTREE_P3_HEALTH, &[Health(Share(0.7))]),
        ],
        otherwise: &[
            At(SCADUTREE_P2, &[Health(Points(1)), Play(20003)]),
            At(SCADUTREE_P2_HEALTH, &[Health(Points(1))]),
        ],
    },
];
