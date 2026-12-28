//! Names that every script shares, for what a compiled one no longer has.

/// Words that can't be names.
pub(crate) fn is_name(text: &str) -> bool {
    crate::decompile::is_ident(text)
}

/// The name of parameter `index` of `count` when the function is one the game
/// or a shared script calls, or an `ActNN` that `Common_Battle_Activate` does. All scripts whose
/// names survived use these same ones for them.
pub(super) fn parameter(function: &str, count: usize, index: usize) -> Option<&'static str> {
    const GOAL: [&str; 4] = ["self", "ai", "goal", "num"];
    const ACT: [&str; 3] = ["ai", "goal", "paramTbl"];
    const EVENT: [&str; 2] = ["proxy", "param"];
    let names: &[&str] = match function.rsplit_once(['_', '.', ':']) {
        Some(("Goal", "Initialize")) if count == 4 => &GOAL,
        Some(("Goal", "Activate" | "Update" | "Terminate" | "Interrupt")) if count == 3 => {
            &GOAL[..3]
        }
        Some(("OnIf", _)) if count == 3 => &["ai", "goal", "codeNo"],
        _ if count == 2 && function.starts_with("OnEvent_") => &EVENT,
        Some((_, "Update")) if count == 3 => &["ai", "goal", "dT"],
        Some((_, act)) if count == 3 && is_act(act) => &ACT,
        // A script's own, called like the game's.
        _ if matches!(count, 3 | 4) && function.starts_with("Goal.") => &GOAL[..3],
        Some((rest, "AdjustSpace")) if count == 3 && rest.ends_with("_ActAfter") => &ACT,
        Some((_, "Logic")) if count == 1 => &ACT[..1],
        Some((_, "Activate" | "Update" | "Terminate" | "Interupt" | "Interrupt")) if count == 2 => {
            &ACT[..2]
        }
        _ => &[],
    };
    names.get(index).copied()
}

/// `Act01`.
fn is_act(name: &str) -> bool {
    (name.strip_prefix("Act")).is_some_and(|number| {
        !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
    })
}

/// What a goal is given, its life first. The scripts that make the goals
/// register what most of these are.
pub(super) fn goal(goal: &str) -> &'static [&'static str] {
    /// One that turns first and has a limit for it.
    const TUNABLE: &[&str] = &[
        "life",
        "animation",
        "target",
        "successDist",
        "turnTime",
        "frontAngle",
        "upperAngle",
        "lowerAngle",
    ];
    const ATTACK: &[&str] = &[
        "life",
        "animation",
        "target",
        "successDist",
        "upperAngle",
        "lowerAngle",
        "successAngle",
    ];
    const LEAVE: &[&str] = &[
        "life",
        "target",
        "leaveDist",
        "turnTarget",
        "isWalk",
        "guardAnimation",
        "guardResult",
        "isGuardLifeSuccess",
        "pathCheckDist",
    ];
    let Some(name) = goal.strip_prefix("GOAL_COMMON_") else {
        return match goal {
            "GOAL_EnemyMultiAttack" => &[
                "life",
                "target",
                "comboOdds",
                "attack1",
                "attack2",
                "attack3",
                "attack4",
                "attack5",
                "attack6",
            ],
            "GOAL_EnemyBeforeAttack" => &[
                "life",
                "target",
                "turnTarget",
                "action",
                "walkDist",
                "runDist",
                "runOdds",
                "guardOdds",
                "backstepOdds",
                "frontStepOdds",
                "stepInterval",
            ],
            _ => &ATTACK[..1],
        };
    };
    match name {
        "SpinStep" => &[
            "life",
            "animation",
            "target",
            "turnTime",
            "side",
            "checkDist",
        ],
        "StepSafety" => &[
            "life",
            "frontWeight",
            "backWeight",
            "leftWeight",
            "rightWeight",
            "target",
            "checkDist",
            "turnTime",
            "successIfUnsafe",
        ],
        "SidewayMove" => &[
            "life",
            "target",
            "isRight",
            "angle",
            "isWalk",
            "isLifeSuccess",
            "guardAnimation",
            "guardResult",
            "isGuardLifeSuccess",
        ],
        "ApproachTarget" | "ApproachTarget_ParallelMov" => &[
            "life",
            "target",
            "stopDist",
            "turnTarget",
            "isWalk",
            "guardAnimation",
            "guardResult",
            "isGuardLifeSuccess",
            "distType",
        ],
        "ApproachSettingDirection" | "ApproachAround" => &[
            "life",
            "target",
            "stopDist",
            "turnTarget",
            "isWalk",
            "guardAnimation",
            "direction",
            "directionDist",
            "isLifeSuccess",
        ],
        "MoveToSomewhere" => &[
            "life",
            "target",
            "direction",
            "stopDist",
            "turnTarget",
            "isWalk",
        ],
        "DashTarget" => &[
            "life",
            "target",
            "stopDist",
            "turnTarget",
            "guardAnimation",
            "guardResult",
            "isGuardLifeSuccess",
        ],
        "LeaveTarget" | "LeaveTargetToPathEnd" | "LeaveTarget_Continuous" => LEAVE,
        "Turn" => &[
            "life",
            "target",
            "angle",
            "guardAnimation",
            "guardResult",
            "isGuardLifeSuccess",
        ],
        "WalkAround_Anywhere" => &[
            "life",
            "stopDist",
            "moveTime",
            "isWalk",
            "lookAnimation",
            "lookTime",
            "lookCount",
            "isLookFirst",
            "isNewPoint",
            "isLookFinished",
        ],
        "NPCStepAttack" => &["life", "target", "distR1", "distR2", "oddsR1"],
        "CommonAttack" => &[
            "life",
            "animation",
            "target",
            "successDist",
            "successAngle",
            "turnTime",
            "frontAngle",
            "isCombo",
            "isMoveCancel",
            "isGuardBreak",
            "isTurn",
            "upperAngle",
            "lowerAngle",
        ],
        "AttackTunableSpin"
        | "ComboAttackTunableSpin"
        | "GuardBreakTunable"
        | "EndureAttack"
        | "StabCounterAttack" => TUNABLE,
        name if name.starts_with("ComboTunable") => TUNABLE,
        "Attack" | "GuardBreakAttack" => ATTACK,
        name if name.starts_with("Combo") || name.starts_with("Nonspinning") => ATTACK,
        _ => &ATTACK[..1],
    }
}

/// What a function that every script can call is given. The scripts of Dark
/// Souls Remastered still have names for these, and the later games kept the
/// functions as they were.
pub(super) fn shared(function: &str) -> &'static [&'static str] {
    match function {
        "Damaged_Act"
        | "FarDamaged_Act"
        | "FindAttack_Act"
        | "FindGuardBreak_Act"
        | "FindGuardFinish_Act"
        | "GuardBreak_Act"
        | "MissSwing_Int"
        | "Shoot_1kind"
        | "SuccessGuard_Act"
        | "UseItem_Act" => &["ai", "goal", "responseDist", "responseOdds"],
        "GuardBreak_Attack" | "MissSwing_Attack" | "SuccessGuard_Attack" => {
            &["ai", "goal", "responseDist", "responseOdds", "animation"]
        }
        "Damaged_Step" | "FindAttack_Step" => &[
            "ai",
            "goal",
            "responseDist",
            "responseOdds",
            "backWeight",
            "leftWeight",
            "rightWeight",
            "checkDist",
        ],
        "Damaged_Guard" | "FindAttack_Guard" => &[
            "ai",
            "goal",
            "responseDist",
            "responseOdds",
            "leaveOdds",
            "sideTime",
            "leaveDist",
        ],
        "Damaged_Step_or_Guard" | "FindAttack_Step_or_Guard" => &[
            "ai",
            "goal",
            "responseDist",
            "responseOdds",
            "stepOdds",
            "backWeight",
            "leftWeight",
            "rightWeight",
            "checkDist",
            "leaveOdds",
            "sideTime",
            "leaveDist",
        ],
        "Shoot_2dist" => &["ai", "goal", "nearDist", "farDist", "nearOdds", "farOdds"],
        "Parry_Act" => &[
            "ai",
            "goal",
            "parryDist",
            "parryAngle",
            "throwDist",
            "throwAngle",
        ],
        "GetWellSpace_Act" | "GetWellSpace_Act_IncludeSidestep" => &[
            "ai",
            "goal",
            "guardOdds",
            "noActOdds",
            "backAndSideOdds",
            "backOdds",
            "waitOdds",
            "backstepOdds",
            "sidestepOdds",
        ],
        "Kankyaku_Act" | "Torimaki_Act" => &["ai", "goal", "guardOdds"],
        "Approach_and_GuardBreak_Act" => &[
            "ai",
            "goal",
            "stopDist",
            "runDist",
            "guardOdds",
            "guardBreakAnimation",
            "guardBreakDist",
            "animation",
            "successDist",
        ],
        name if super::marks::act(name).is_some() => &["ai", "goal"],
        name if name.starts_with("defAct") => &["ai", "goal", "paramTbl"],
        "Platoon_Common_Act" => &["platoon"],
        "SelectOddsIndex" => &["ai", "oddsTbl"],
        "GET_PARAM_IF_NIL_DEF" => &["param", "defaultParam"],
        "Common_Battle_Activate" => &[
            "ai",
            "goal",
            "probabilities",
            "acts",
            "afterAct",
            "paramTbls",
        ],
        "REGIST_FUNC" => &["ai", "goal", "func", "paramTbl"],
        "SetCoolTime" => &["ai", "goal"],
        "Common_Clear_Param" => &["probabilities", "acts", "paramTbls"],
        name if name.ends_with("Approach_Act_Flex") => &[
            "ai",
            "goal",
            "stopDist",
            "walkDist",
            "runDist",
            "runOdds",
            "guardOdds",
            "walkLife",
            "runLife",
        ],
        "Approach_Act" | "NPC_Approach_Act" | "BusyApproach_Act" => {
            &["ai", "goal", "stopDist", "runDist", "guardOdds", "life"]
        }
        "Approach_or_Leave_Act" => &[
            "ai",
            "goal",
            "leaveDist",
            "stopDist",
            "runDist",
            "guardOdds",
        ],
        "Approach_and_Attack_Act" => &[
            "ai",
            "goal",
            "stopDist",
            "runDist",
            "guardOdds",
            "animation",
            "successDist",
            "turnTime",
            "frontAngle",
        ],
        "KeepDist_and_Attack_Act" => &[
            "ai",
            "goal",
            "leaveDist",
            "stopDist",
            "runDist",
            "guardOdds",
            "animation",
            "successDist",
        ],
        "Shoot_Act" => &["ai", "goal", "firstShot", "nextShot", "shots"],
        "RebByOpGuard_Step" | "MissSwingSelf_Step" => &[
            "ai",
            "goal",
            "odds",
            "backWeight",
            "leftWeight",
            "rightWeight",
            "checkDist",
        ],
        "SpaceCheck" => &["ai", "goal", "angle", "checkDist"],
        _ => &[],
    }
}
