use crate::domain::Section;
use veyveytool_games::{
    Command, Game, OptCmd, ValCmd, bloodborne, darksouls1, darksouls2, darksouls3, eldenring,
};

pub fn controls(game: Game, section: Section) -> &'static [Command] {
    match (game, section) {
        (Game::DarkSouls1, Section::Player) => darksouls1_controls::PLAYER,
        (Game::DarkSouls1, Section::Target) => darksouls1_controls::TARGET,
        (Game::DarkSouls1, Section::Utility) => darksouls1_controls::UTILITY,
        (Game::DarkSouls1, Section::Events) => darksouls1_controls::EVENTS,
        (Game::DarkSouls2, Section::Player) => darksouls2_controls::PLAYER,
        (Game::DarkSouls2, Section::Target) => darksouls2_controls::TARGET,
        (Game::DarkSouls2, Section::Utility) => darksouls2_controls::UTILITY,
        (Game::DarkSouls2, Section::Events) => darksouls2_controls::EVENTS,
        (Game::DarkSouls3, Section::Player) => darksouls3_controls::PLAYER,
        (Game::DarkSouls3, Section::Target) => darksouls3_controls::TARGET,
        (Game::DarkSouls3, Section::Utility) => darksouls3_controls::UTILITY,
        (Game::DarkSouls3, Section::Events) => darksouls3_controls::EVENTS,
        (Game::Bloodborne, Section::Player) => bloodborne_controls::PLAYER,
        (Game::Bloodborne, Section::Target) => bloodborne_controls::TARGET,
        (Game::Bloodborne, Section::Utility) => bloodborne_controls::UTILITY,
        (Game::Bloodborne, Section::Events) => bloodborne_controls::EVENTS,
        (Game::EldenRing, Section::Player) => eldenring_controls::PLAYER,
        (Game::EldenRing, Section::Target) => eldenring_controls::TARGET,
        (Game::EldenRing, Section::Utility) => eldenring_controls::UTILITY,
        (Game::EldenRing, Section::Events) => eldenring_controls::EVENTS,
        (game, Section::AttachOptions) => attach_options(game),
        (
            _,
            Section::Travel
            | Section::Camera
            | Section::Map
            | Section::Inspector
            | Section::Fights
            | Section::Items
            | Section::Diagnostics
            | Section::Help,
        ) => &[],
    }
}

mod darksouls1_controls {
    use super::{Command, ValCmd, darksouls1};
    use veyveytool_game::command::{StatCommand, ValueCommand};

    struct Stat(&'static dyn ValueCommand<u32>);
    impl std::fmt::Display for Stat {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            self.0.fmt(f)
        }
    }
    impl StatCommand for Stat {
        fn get(&self) -> anyhow::Result<u32> {
            Ok(self.0.get()?)
        }
        fn set(&self, value: u32) -> anyhow::Result<()> {
            self.0.set(value)
        }
    }

    pub const PLAYER: &[Command] = &[
        Command::Toggle(&darksouls1::player::NoDeath),
        Command::Toggle(&darksouls1::player::NoDamage),
        Command::Toggle(&darksouls1::player::InfiniteStamina),
        Command::Toggle(&darksouls1::player::InfinitePoise),
        Command::Toggle(&darksouls1::player::InfiniteConsumables),
        Command::Toggle(&darksouls1::player::InfiniteArrows),
        Command::Toggle(&darksouls1::player::InfiniteCasts),
        Command::Toggle(&darksouls1::player::Hidden),
        Command::Toggle(&darksouls1::player::Silent),
        Command::Toggle(&darksouls1::player::OneShot),
        Command::Toggle(&darksouls1::player::NoGravity),
        Command::Value(ValCmd::U32(&darksouls1::player::Hp)),
        Command::Value(ValCmd::U32(&darksouls1::player::MaxHp)),
        Command::Value(ValCmd::U32(&darksouls1::player::Stamina)),
        Command::Value(ValCmd::U32(&darksouls1::player::Souls)),
        Command::Value(ValCmd::U32(&darksouls1::player::Humanity)),
        Command::Value(ValCmd::F32(&darksouls1::player::AnimationSpeed)),
        Command::Value(ValCmd::U32(&darksouls1::effect::ApplyEffect)),
        Command::Value(ValCmd::U32(&darksouls1::effect::RemoveEffect)),
        Command::Unit(&darksouls1::player::Heal),
        Command::Unit(&darksouls1::player::Rtsr),
        Command::Unit(&darksouls1::player::GiveSouls),
        Command::Unit(&darksouls1::player::Die),
        Command::Unit(&darksouls1::player::RestoreCasts),
        Command::Unit(&darksouls1::player::BreakRightHand1),
        Command::Unit(&darksouls1::player::BreakRightHand2),
        Command::Unit(&darksouls1::player::BreakLeftHand1),
        Command::Unit(&darksouls1::player::BreakLeftHand2),
        Command::Stat(&Stat(&darksouls1::player::Vitality)),
        Command::Stat(&Stat(&darksouls1::player::Attunement)),
        Command::Stat(&Stat(&darksouls1::player::Endurance)),
        Command::Stat(&Stat(&darksouls1::player::Strength)),
        Command::Stat(&Stat(&darksouls1::player::Dexterity)),
        Command::Stat(&Stat(&darksouls1::player::Resistance)),
        Command::Stat(&Stat(&darksouls1::player::Intelligence)),
        Command::Stat(&Stat(&darksouls1::player::Faith)),
    ];

    pub const TARGET: &[Command] = &[
        Command::Value(ValCmd::U32(&darksouls1::target::TargetHp)),
        Command::Value(ValCmd::U32(&darksouls1::target::RepeatAction)),
        Command::Value(ValCmd::U32(&darksouls1::target::TargetMaxHp)),
        Command::Value(ValCmd::U32(&darksouls1::target::TargetPoison)),
        Command::Value(ValCmd::U32(&darksouls1::target::TargetToxic)),
        Command::Value(ValCmd::U32(&darksouls1::target::TargetBleed)),
        Command::Value(ValCmd::F32(&darksouls1::target::TargetPoise)),
        Command::Value(ValCmd::F32(&darksouls1::target::TargetPoiseTimer)),
        Command::Value(ValCmd::F32(&darksouls1::target::TargetSpeed)),
        Command::Toggle(&darksouls1::target::TargetNoDamage),
        Command::Toggle(&darksouls1::target::TargetNoDeath),
        Command::Toggle(&darksouls1::target::TargetNoHit),
        Command::Toggle(&darksouls1::target::TargetDisableAi),
        Command::Toggle(&darksouls1::target::SaveTargetHook),
        Command::Unit(&darksouls1::target::TargetHeal),
        Command::Unit(&darksouls1::target::TargetKill),
    ];

    pub const UTILITY: &[Command] = &[
        Command::Toggle(&darksouls1::player::AllNoDeath),
        Command::Toggle(&darksouls1::player::AllNoDamage),
        Command::Toggle(&darksouls1::player::AllNoHit),
        Command::Toggle(&darksouls1::player::AllNoAttack),
        Command::Toggle(&darksouls1::player::AllNoMove),
        Command::Toggle(&darksouls1::player::DisableAi),
        Command::Toggle(&darksouls1::utility::InfiniteDurability),
        Command::Toggle(&darksouls1::utility::NoRoll),
        Command::Toggle(&darksouls1::utility::DeathCam),
        Command::Toggle(&darksouls1::utility::FastQuitout),
        Command::Toggle(&darksouls1::practice::NegateEnemyHits),
        Command::Toggle(&darksouls1::practice::HealEnemiesOnHit),
        Command::Toggle(&darksouls1::utility::WarpHomePose),
        Command::Toggle(&darksouls1::utility::GuaranteedBkhDrop),
        Command::Toggle(&darksouls1::utility::FilterOverride),
        Command::Toggle(&darksouls1::utility::StopFourKings),
        Command::Toggle(&darksouls1::noclip::NoClip),
        Command::Toggle(&darksouls1::utility::HideMap),
        Command::Toggle(&darksouls1::utility::HideObjects),
        Command::Toggle(&darksouls1::utility::HideCharacters),
        Command::Toggle(&darksouls1::utility::HideEffects),
        Command::Toggle(&darksouls1::debug_draw::DrawHitboxes),
        Command::Toggle(&darksouls1::debug_draw::DrawEvents),
        Command::Toggle(&darksouls1::debug_draw::DrawSoundView),
        Command::Value(ValCmd::F32(&darksouls1::noclip::NoClipSpeed)),
        Command::Value(ValCmd::F32(&darksouls1::utility::GameSpeed)),
        Command::Value(ValCmd::F32(&darksouls1::utility::Brightness)),
        Command::Value(ValCmd::U32(&darksouls1::player::NewGame)),
        Command::Value(ValCmd::U32(&darksouls1::travel::LastBonfire)),
        Command::Value(ValCmd::U32(&darksouls1::travel::Warp)),
        Command::Unit(&darksouls1::travel::SavePosition),
        Command::Unit(&darksouls1::travel::RestorePosition),
        Command::Unit(&darksouls1::travel::SavePosition2),
        Command::Unit(&darksouls1::travel::RestorePosition2),
        Command::Unit(&darksouls1::travel::UnlockBonfireWarps),
        Command::Unit(&darksouls1::utility::Quitout),
    ];

    pub const EVENTS: &[Command] = &[
        Command::Toggle(&darksouls1::event::StartEventLogger),
        Command::Toggle(&darksouls1::event::DisableEvents),
        Command::Unit(&darksouls1::event::UnlockKalameet),
        Command::Unit(&darksouls1::event::OpenSensGate),
        Command::Unit(&darksouls1::event::PlaceLordvessel),
        Command::Unit(&darksouls1::event::DrainNewLondo),
        Command::Unit(&darksouls1::event::GriggsToFirelink),
        Command::Unit(&darksouls1::event::LoganToFirelink),
        Command::Unit(&darksouls1::event::LaurentiusToFirelink),
        Command::Unit(&darksouls1::event::RingQuelaagBell),
        Command::Unit(&darksouls1::event::RingGargoyleBell),
    ];
}

mod darksouls2_controls {
    use super::{Command, ValCmd, darksouls2};

    pub const PLAYER: &[Command] = &[
        Command::Toggle(&darksouls2::player::NoDeath),
        Command::Toggle(&darksouls2::player::NoDamage),
        Command::Toggle(&darksouls2::player::NoHit),
        Command::Toggle(&darksouls2::player::OneShot),
        Command::Toggle(&darksouls2::player::InfinitePoise),
        Command::Toggle(&darksouls2::player::InfiniteStamina),
        Command::Toggle(&darksouls2::player::InfiniteDurability),
        Command::Toggle(&darksouls2::player::InfiniteConsumables),
        Command::Toggle(&darksouls2::player::InfiniteCasts),
        Command::Toggle(&darksouls2::player::NoHollowing),
        Command::Toggle(&darksouls2::player::NoSoulLoss),
        Command::Toggle(&darksouls2::player::NoSoulGain),
        Command::Toggle(&darksouls2::player::NoSoulMemoryGain),
        Command::Toggle(&darksouls2::player::Hidden),
        Command::Toggle(&darksouls2::player::Silent),
        Command::Value(ValCmd::I32(&darksouls2::player::Health)),
        Command::Value(ValCmd::I32(&darksouls2::player::Stamina)),
        Command::Value(ValCmd::U32(&darksouls2::player::Souls)),
        Command::Value(ValCmd::F32(&darksouls2::player::AnimationSpeed)),
        Command::Unit(&darksouls2::player::Heal),
        Command::Unit(&darksouls2::player::Rtsr),
        Command::Unit(&darksouls2::player::Die),
        Command::Unit(&darksouls2::player::RestoreCasts),
        Command::Unit(&darksouls2::player::RestoreHumanity),
        Command::Value(ValCmd::U32(&darksouls2::player::ApplyEffect)),
        Command::Unit(&darksouls2::player::Rest),
        Command::Unit(&darksouls2::player::SavePosition),
        Command::Unit(&darksouls2::player::RestorePosition),
        Command::Unit(&darksouls2::player::SavePosition2),
        Command::Unit(&darksouls2::player::RestorePosition2),
        Command::Stat(&darksouls2::player::Stat::Vigor),
        Command::Stat(&darksouls2::player::Stat::Endurance),
        Command::Stat(&darksouls2::player::Stat::Vitality),
        Command::Stat(&darksouls2::player::Stat::Attunement),
        Command::Stat(&darksouls2::player::Stat::Strength),
        Command::Stat(&darksouls2::player::Stat::Dexterity),
        Command::Stat(&darksouls2::player::Stat::Intelligence),
        Command::Stat(&darksouls2::player::Stat::Faith),
        Command::Stat(&darksouls2::player::Stat::Adaptability),
    ];

    pub const TARGET: &[Command] = &[
        Command::Value(ValCmd::I32(&darksouls2::target::Health)),
        Command::Value(ValCmd::F32(&darksouls2::target::HealthPercentage)),
        Command::Unit(&darksouls2::target::Kill),
        Command::Value(ValCmd::I32(&darksouls2::target::RepeatAction)),
        Command::Value(ValCmd::F32(&darksouls2::target::Speed)),
        Command::Toggle(&darksouls2::target::NoDamage),
        Command::Toggle(&darksouls2::target::RepeatLastAction),
        Command::Toggle(&darksouls2::target::DisableAi),
        Command::Toggle(&darksouls2::target::DisableAiExceptTarget),
    ];

    pub const UTILITY: &[Command] = &[
        Command::Toggle(&darksouls2::player::AllNoDeath),
        Command::Toggle(&darksouls2::player::AllNoDamage),
        Command::Toggle(&darksouls2::utility::AllDisableAi),
        Command::Toggle(&darksouls2::utility::HideCharacters),
        Command::Toggle(&darksouls2::utility::HideMap),
        Command::Toggle(&darksouls2::utility::GuaranteedDrop),
        Command::Toggle(&darksouls2::utility::FastQuitout),
        Command::Toggle(&darksouls2::utility::SkipCredits),
        Command::Toggle(&darksouls2::utility::DisableRoll),
        Command::Toggle(&darksouls2::utility::DisableBackstep),
        Command::Toggle(&darksouls2::utility::NoBabyJumps),
        Command::Toggle(&darksouls2::utility::DisableDoubleClick),
        Command::Value(ValCmd::F32(&darksouls2::utility::GameSpeed)),
        Command::Unit(&darksouls2::utility::Quitout),
        Command::Unit(&darksouls2::utility::ForceSave),
        Command::Value(ValCmd::U8(&darksouls2::utility::NewGameCycle)),
        Command::Unit(&darksouls2::utility::TriggerNewGame),
    ];

    pub const EVENTS: &[Command] = &[
        Command::Toggle(&darksouls2::event::KingsRingAcquired),
        Command::Toggle(&darksouls2::event::NashandraUnlocked),
        Command::Toggle(&darksouls2::event::AldiaUnlocked),
        Command::Toggle(&darksouls2::event::FlexileShipDocked),
        Command::Unit(&darksouls2::event::OpenBelfryGargoylesGate),
        Command::Unit(&darksouls2::event::CloseBelfryGargoylesGate),
        Command::Toggle(&darksouls2::event::MythaPoisonDrained),
        Command::Toggle(&darksouls2::event::BrumeTowerActivated),
        Command::Toggle(&darksouls2::event::AavaVisible),
        Command::Toggle(&darksouls2::event::UndoAlsanasSeal),
        Command::Toggle(&darksouls2::event::SkipIvoryKingGauntlet),
        Command::Toggle(&darksouls2::event::DisableLoyceKnights),
        Command::Toggle(&darksouls2::event::DarkChasmLitShadedWoods),
        Command::Toggle(&darksouls2::event::DarkChasmLitDrangleicCastle),
        Command::Toggle(&darksouls2::event::DarkChasmLitBlackGulch),
        Command::Toggle(&darksouls2::event::FreeLoyceKnightOuterWall),
        Command::Toggle(&darksouls2::event::FreeLoyceKnightAbandonedDwelling),
        Command::Toggle(&darksouls2::event::FreeLoyceKnightLowerGarrison),
    ];
}

mod darksouls3_controls {
    use super::{Command, ValCmd, darksouls3};

    pub const PLAYER: &[Command] = &[
        Command::Toggle(&darksouls3::player::NoDeath),
        Command::Toggle(&darksouls3::player::NoDamage),
        Command::Toggle(&darksouls3::player::NoHit),
        Command::Toggle(&darksouls3::player::InfinitePoise),
        Command::Toggle(&darksouls3::player::OneShot),
        Command::Toggle(&darksouls3::player::InfiniteStamina),
        Command::Toggle(&darksouls3::player::InfiniteFp),
        Command::Toggle(&darksouls3::player::InfiniteConsumables),
        Command::Toggle(&darksouls3::player::InfiniteArrows),
        Command::Toggle(&darksouls3::player::InfiniteDurability),
        Command::Toggle(&darksouls3::player::Hidden),
        Command::Toggle(&darksouls3::player::Silent),
        Command::Value(ValCmd::I32(&darksouls3::player::Health)),
        Command::Value(ValCmd::I32(&darksouls3::player::Fp)),
        Command::Value(ValCmd::I32(&darksouls3::player::Stamina)),
        Command::Value(ValCmd::U32(&darksouls3::player::Souls)),
        Command::Value(ValCmd::F32(&darksouls3::player::AnimationSpeed)),
        Command::Value(ValCmd::U32(&darksouls3::player::ApplyEffect)),
        Command::Value(ValCmd::U32(&darksouls3::player::RemoveEffect)),
        Command::Unit(&darksouls3::player::Heal),
        Command::Unit(&darksouls3::player::Rtsr),
        Command::Unit(&darksouls3::player::Rest),
        Command::Unit(&darksouls3::player::Ember),
        Command::Unit(&darksouls3::player::Die),
        Command::Unit(&darksouls3::player::SavePosition),
        Command::Unit(&darksouls3::player::RestorePosition),
        Command::Unit(&darksouls3::player::SavePosition2),
        Command::Unit(&darksouls3::player::RestorePosition2),
        Command::Stat(&darksouls3::player::Stat::Vigor),
        Command::Stat(&darksouls3::player::Stat::Attunement),
        Command::Stat(&darksouls3::player::Stat::Endurance),
        Command::Stat(&darksouls3::player::Stat::Vitality),
        Command::Stat(&darksouls3::player::Stat::Strength),
        Command::Stat(&darksouls3::player::Stat::Dexterity),
        Command::Stat(&darksouls3::player::Stat::Intelligence),
        Command::Stat(&darksouls3::player::Stat::Faith),
        Command::Stat(&darksouls3::player::Stat::Luck),
    ];

    pub const TARGET: &[Command] = &[
        Command::Value(ValCmd::I32(&darksouls3::target::Health)),
        Command::Value(ValCmd::F32(&darksouls3::target::HealthPercentage)),
        Command::Unit(&darksouls3::target::Kill),
        Command::Value(ValCmd::U8(&darksouls3::target::RepeatAction)),
        Command::Toggle(&darksouls3::target::RepeatLastAction),
        Command::Toggle(&darksouls3::target::NoDamage),
        Command::Toggle(&darksouls3::target::NoStagger),
        Command::Toggle(&darksouls3::target::DisableAi),
        Command::Toggle(&darksouls3::target::DisableAiExceptTarget),
        Command::Toggle(&darksouls3::target::NoAttack),
        Command::Toggle(&darksouls3::target::NoMove),
        Command::Value(ValCmd::F32(&darksouls3::target::Speed)),
    ];

    pub const UTILITY: &[Command] = &[
        Command::Toggle(&darksouls3::player::AllNoDeath),
        Command::Toggle(&darksouls3::player::AllNoDamage),
        Command::Toggle(&darksouls3::player::AllNoAttack),
        Command::Toggle(&darksouls3::player::AllNoMove),
        Command::Toggle(&darksouls3::player::AllNoUpdate),
        Command::Toggle(&darksouls3::utility::FreezeWorld),
        Command::Toggle(&darksouls3::utility::DisableRoll),
        Command::Toggle(&darksouls3::utility::GuaranteedDrop),
        Command::Toggle(&darksouls3::utility::HideMap),
        Command::Toggle(&darksouls3::utility::HideObjects),
        Command::Toggle(&darksouls3::utility::HideCharacters),
        Command::Toggle(&darksouls3::utility::HideEffects),
        Command::Toggle(&darksouls3::debug_draw::DrawHitboxes),
        Command::Toggle(&darksouls3::debug_draw::DrawLowHit),
        Command::Toggle(&darksouls3::debug_draw::DrawHighHit),
        Command::Toggle(&darksouls3::debug_draw::DrawRagdolls),
        Command::Toggle(&darksouls3::debug_draw::DrawEvents),
        Command::Toggle(&darksouls3::debug_draw::DrawNavigationRoute),
        Command::Toggle(&darksouls3::debug_draw::AllTargetingView),
        Command::Toggle(&darksouls3::event::DisableEvents),
        Command::Toggle(&darksouls3::utility::DisableCameraFollow),
        Command::Toggle(&darksouls3::utility::AccessFullShops),
        Command::Toggle(&darksouls3::utility::StutterFix),
        Command::Value(ValCmd::F32(&darksouls3::utility::FpsCap)),
        Command::Value(ValCmd::F32(&darksouls3::utility::GameSpeed)),
        Command::Value(ValCmd::U32(&darksouls3::utility::ClearCount)),
        Command::Unit(&darksouls3::utility::Quitout),
    ];

    pub const EVENTS: &[Command] = &[Command::Unit(&darksouls3::event::UnlockMidir)];
}

mod bloodborne_controls {
    use super::{Command, ValCmd, bloodborne};

    pub const PLAYER: &[Command] = &[
        Command::Toggle(&bloodborne::player::NoDeath),
        Command::Toggle(&bloodborne::player::InfiniteStamina),
        Command::Toggle(&bloodborne::player::AllNoDead),
        Command::Toggle(&bloodborne::player::AllNoDamage),
        Command::Toggle(&bloodborne::player::AllNoHit),
        Command::Toggle(&bloodborne::player::AllNoAttack),
        Command::Toggle(&bloodborne::player::AllNoMove),
        Command::Value(ValCmd::I32(&bloodborne::player::Health)),
        Command::Value(ValCmd::U32(&bloodborne::player::BloodEchoes)),
        Command::Value(ValCmd::U32(&bloodborne::player::Insight)),
        Command::Stat(&bloodborne::player::Stat::Vitality),
        Command::Stat(&bloodborne::player::Stat::Endurance),
        Command::Stat(&bloodborne::player::Stat::Strength),
        Command::Stat(&bloodborne::player::Stat::Skill),
        Command::Stat(&bloodborne::player::Stat::Bloodtinge),
        Command::Stat(&bloodborne::player::Stat::Arcane),
    ];

    pub const TARGET: &[Command] = &[
        Command::Value(ValCmd::I32(&bloodborne::target::Health)),
        Command::Value(ValCmd::F32(&bloodborne::target::HealthPercentage)),
        Command::Unit(&bloodborne::target::Kill),
        Command::Value(ValCmd::U8(&bloodborne::target::RepeatAction)),
        Command::Toggle(&bloodborne::target::RepeatLastAction),
    ];

    pub const UTILITY: &[Command] = &[
        Command::Value(ValCmd::U32(&bloodborne::utility::ClearCount)),
        Command::Unit(&bloodborne::utility::Quitout),
    ];

    pub const EVENTS: &[Command] = &[
        Command::Toggle(&bloodborne::event::NightTime),
        Command::Toggle(&bloodborne::event::BloodMoon),
    ];
}

mod eldenring_controls {
    use super::{Command, ValCmd, eldenring};

    pub const PLAYER: &[Command] = &[
        Command::Toggle(&eldenring::player::NoDeath),
        Command::Toggle(&eldenring::player::NoDamage),
        Command::Toggle(&eldenring::player::NoHit),
        Command::Toggle(&eldenring::player::NoGravity),
        Command::Toggle(&eldenring::player::InfinitePoise),
        Command::Toggle(&eldenring::player::OneShot),
        Command::Toggle(&eldenring::player::RuneArc),
        Command::Toggle(&eldenring::player::Silent),
        Command::Toggle(&eldenring::player::Hidden),
        Command::Toggle(&eldenring::player::InfiniteStamina),
        Command::Toggle(&eldenring::player::InfiniteFp),
        Command::Toggle(&eldenring::player::InfiniteConsumables),
        Command::Toggle(&eldenring::player::InfiniteArrows),
        Command::Toggle(&eldenring::player::NoRuneLossOnDeath),
        Command::Toggle(&eldenring::player::NoRuneGain),
        Command::Toggle(&eldenring::player::NoRuneArcLoss),
        Command::Toggle(&eldenring::player::NoTimePassOnDeath),
        Command::Toggle(&eldenring::player::SetRfbsOnLoad),
        Command::Toggle(&eldenring::player::TorrentAnywhere),
        Command::Toggle(&eldenring::player::TorrentNoDeath),
        Command::Value(ValCmd::I32(&eldenring::player::Health)),
        Command::Value(ValCmd::I32(&eldenring::player::Fp)),
        Command::Value(ValCmd::I32(&eldenring::player::Stamina)),
        Command::Unit(&eldenring::player::Heal),
        Command::Unit(&eldenring::player::Rfbs),
        Command::Value(ValCmd::U32(&eldenring::player::ApplyEffect)),
        Command::Value(ValCmd::U32(&eldenring::player::RemoveEffect)),
        Command::Value(ValCmd::U32(&eldenring::player::Runes)),
        Command::Value(ValCmd::F32(&eldenring::player::AnimationSpeed)),
        Command::Unit(&eldenring::player::Die),
        Command::Unit(&eldenring::player::Rest),
        Command::Unit(&eldenring::player::SavePosition),
        Command::Unit(&eldenring::player::RestorePosition),
        Command::Unit(&eldenring::player::SavePosition2),
        Command::Unit(&eldenring::player::RestorePosition2),
        Command::Stat(&eldenring::player::Stat::Vigor),
        Command::Stat(&eldenring::player::Stat::Mind),
        Command::Stat(&eldenring::player::Stat::Endurance),
        Command::Stat(&eldenring::player::Stat::Strength),
        Command::Stat(&eldenring::player::Stat::Dexterity),
        Command::Stat(&eldenring::player::Stat::Intelligence),
        Command::Stat(&eldenring::player::Stat::Faith),
        Command::Stat(&eldenring::player::Stat::Arcane),
        Command::Stat(&eldenring::player::Stat::ScadutreeBlessing),
        Command::Stat(&eldenring::player::Stat::ReveredSpiritAsh),
    ];

    pub const TARGET: &[Command] = &[
        Command::Value(ValCmd::I32(&eldenring::target::Health)),
        Command::Value(ValCmd::F32(&eldenring::target::HealthPercentage)),
        Command::Unit(&eldenring::target::Kill),
        Command::Unit(&eldenring::target::KillAllButTarget),
        Command::Unit(&eldenring::phases::NextPhase),
        Command::Value(ValCmd::Phase(&eldenring::phases::ForcePhase)),
        Command::Value(ValCmd::U8(&eldenring::target::RepeatAction)),
        Command::Value(ValCmd::ActArray(&eldenring::target::ForceActSequence)),
        Command::Unit(&eldenring::target::ResetPosition),
        Command::Toggle(&eldenring::target::NoDamage),
        Command::Toggle(&eldenring::target::NoStagger),
        Command::Toggle(&eldenring::target::NoHeal),
        Command::Toggle(&eldenring::target::DisableAllExceptTarget),
        Command::Toggle(&eldenring::target::DisableAi),
        Command::Toggle(&eldenring::target::RepeatLastAction),
        Command::Value(ValCmd::F32(&eldenring::target::Speed)),
        Command::Toggle(&eldenring::target::NoAttack),
        Command::Toggle(&eldenring::target::NoMove),
        Command::Toggle(&eldenring::target::TargetingView),
        Command::Value(ValCmd::I32(&eldenring::target::RequestAnimation)),
    ];

    pub const UTILITY: &[Command] = &[
        Command::Toggle(&eldenring::player::AllNoDeath),
        Command::Toggle(&eldenring::player::AllNoDamage),
        Command::Toggle(&eldenring::player::AllNoHit),
        Command::Toggle(&eldenring::player::AllNoAttack),
        Command::Toggle(&eldenring::player::AllNoMove),
        Command::Toggle(&eldenring::player::AllDisableAi),
        Command::Toggle(&eldenring::utility::DisableLogos),
        Command::Toggle(&eldenring::utility::MuteMusic),
        Command::Toggle(&eldenring::utility::ShowAllMaps),
        Command::Toggle(&eldenring::utility::ShowAllGraces),
        Command::Toggle(&eldenring::utility::NoMapPopups),
        Command::Toggle(&eldenring::utility::StutterFix),
        Command::Toggle(&eldenring::utility::DisableAchievements),
        Command::Toggle(&eldenring::utility::FreezeWorld),
        Command::Toggle(&eldenring::utility::DisableAreaWelcomeMessage),
        Command::Toggle(&eldenring::utility::DrawHitboxes),
        Command::Toggle(&eldenring::utility::MapInCombat),
        Command::Toggle(&eldenring::utility::TravelInDungeons),
        Command::Toggle(&eldenring::utility::GuaranteedDrop),
        Command::Toggle(&eldenring::utility::FullShopLineup),
        Command::Toggle(&eldenring::utility::DrawPlayerSound),
        Command::Toggle(&eldenring::utility::DrawLowHit),
        Command::Toggle(&eldenring::utility::DrawHighHit),
        Command::Toggle(&eldenring::utility::DrawRagdolls),
        Command::Toggle(&eldenring::utility::DrawPoiseBars),
        Command::Value(ValCmd::U32(&eldenring::utility::CollisionDrawMode)),
        Command::Toggle(&eldenring::utility::DrawNavigationRoute),
        Command::Toggle(&eldenring::utility::AllTargetingView),
        Command::Toggle(&eldenring::utility::ReducedTargetingView),
        Command::Value(ValCmd::F32(&eldenring::utility::TargetingViewDistance)),
        Command::Toggle(&eldenring::utility::DrawMapTiles),
        Command::Toggle(&eldenring::utility::DrawMapTilesDetail),
        Command::Toggle(&eldenring::utility::DrawDebugMinimap),
        Command::Toggle(&eldenring::utility::ShowMapTiles),
        Command::Toggle(&eldenring::utility::DrawEvents),
        Command::Toggle(&eldenring::utility::DisableEvents),
        Command::Toggle(&eldenring::utility::HideCharacters),
        Command::Toggle(&eldenring::utility::HideMap),
        Command::Toggle(&eldenring::utility::DisableRoll),
        Command::Toggle(&eldenring::utility::DisableJump),
        Command::Toggle(&eldenring::utility::DisableBackstep),
        Command::Value(ValCmd::F32(&eldenring::utility::FpsCap)),
        Command::Value(ValCmd::F32(&eldenring::utility::GameSpeed)),
        Command::Unit(&eldenring::utility::Quitout),
        Command::Unit(&eldenring::utility::ForceSave),
        Command::Value(ValCmd::U32(&eldenring::utility::ClearCount)),
        Command::Unit(&eldenring::utility::TriggerNewGame),
    ];

    pub const EVENTS: &[Command] = &[
        Command::Toggle(&eldenring::event::DlcClear),
        Command::Unit(&eldenring::event::FightEldenBeast),
        Command::Unit(&eldenring::event::FightFortissax),
        Command::Unit(&eldenring::event::UnlockMetyr),
        Command::Toggle(&eldenring::encounter::RykardNoMega),
        Command::Toggle(&eldenring::encounter::LionPhaseLock),
        Command::Toggle(&eldenring::encounter::LionMinibossPhaseLock),
        Command::Unit(&eldenring::encounter::LionLightning),
        Command::Unit(&eldenring::encounter::LionFrost),
        Command::Unit(&eldenring::encounter::LionWind),
        Command::Unit(&eldenring::encounter::LionMinibossDeathblight),
        Command::Unit(&eldenring::encounter::LionMinibossFrost),
        Command::Unit(&eldenring::encounter::LionMinibossWind),
    ];
}

pub fn attach_options(game: Game) -> &'static [Command] {
    match game {
        Game::DarkSouls2 => DS2_ATTACH,
        Game::Bloodborne => BB_ATTACH,
        Game::EldenRing => ER_ATTACH,
        Game::DarkSouls3 => DS3_ATTACH,
        Game::DarkSouls1 => &[],
    }
}

const DS2_ATTACH: &[Command] = &[
    Command::Toggle(&darksouls2::attach::NoDeath),
    Command::Toggle(&darksouls2::attach::NoDamage),
    Command::Toggle(&darksouls2::attach::NoHit),
    Command::Toggle(&darksouls2::attach::OneShot),
    Command::Toggle(&darksouls2::attach::InfinitePoise),
    Command::Toggle(&darksouls2::attach::InfiniteStamina),
    Command::Toggle(&darksouls2::attach::InfiniteDurability),
    Command::Toggle(&darksouls2::attach::InfiniteConsumables),
    Command::Toggle(&darksouls2::attach::InfiniteCasts),
    Command::Toggle(&darksouls2::attach::NoHollowing),
    Command::Toggle(&darksouls2::attach::NoSoulLoss),
    Command::Toggle(&darksouls2::attach::NoSoulGain),
    Command::Toggle(&darksouls2::attach::NoSoulMemoryGain),
    Command::Toggle(&darksouls2::attach::Hidden),
    Command::Toggle(&darksouls2::attach::Silent),
    Command::Toggle(&darksouls2::attach::SkipCredits),
    Command::Toggle(&darksouls2::attach::GuaranteedDrop),
    Command::Toggle(&darksouls2::attach::FastQuitout),
    Command::Toggle(&darksouls2::attach::DisableRoll),
    Command::Toggle(&darksouls2::attach::DisableBackstep),
    Command::Toggle(&darksouls2::attach::NoBabyJumps),
    Command::Toggle(&darksouls2::attach::DisableDoubleClick),
    Command::Toggle(&darksouls2::attach::SkipIvoryKingGauntlet),
    Command::Toggle(&darksouls2::attach::DisableLoyceKnights),
    Command::Toggle(&darksouls2::attach::StartEventLogger),
];

const DS3_ATTACH: &[Command] = &[
    Command::Toggle(&darksouls3::attach::NoDeath),
    Command::Toggle(&darksouls3::attach::NoDamage),
    Command::Toggle(&darksouls3::attach::NoHit),
    Command::Toggle(&darksouls3::attach::InfinitePoise),
    Command::Toggle(&darksouls3::attach::OneShot),
    Command::Toggle(&darksouls3::attach::Hidden),
    Command::Toggle(&darksouls3::attach::Silent),
    Command::Toggle(&darksouls3::attach::InfiniteStamina),
    Command::Toggle(&darksouls3::attach::InfiniteFp),
    Command::Toggle(&darksouls3::attach::InfiniteConsumables),
    Command::Toggle(&darksouls3::attach::InfiniteArrows),
    Command::Toggle(&darksouls3::attach::InfiniteDurability),
    Command::Toggle(&darksouls3::attach::DisableRoll),
    Command::Toggle(&darksouls3::attach::GuaranteedDrop),
    Command::Option(OptCmd::F32(&darksouls3::attach::FpsCap)),
    Command::Option(OptCmd::F32(&darksouls3::attach::GameSpeed)),
    Command::Toggle(&darksouls3::attach::AccessFullShops),
    Command::Toggle(&darksouls3::attach::StutterFix),
];

const BB_ATTACH: &[Command] = &[Command::Toggle(&bloodborne::attach::NoDeath)];

const ER_ATTACH: &[Command] = &[
    Command::Toggle(&eldenring::attach::NoDeath),
    Command::Toggle(&eldenring::attach::NoDamage),
    Command::Toggle(&eldenring::attach::InfinitePoise),
    Command::Toggle(&eldenring::attach::OneShot),
    Command::Toggle(&eldenring::attach::RuneArc),
    Command::Toggle(&eldenring::attach::Hidden),
    Command::Toggle(&eldenring::attach::Silent),
    Command::Toggle(&eldenring::attach::InfiniteStamina),
    Command::Toggle(&eldenring::attach::InfiniteFp),
    Command::Toggle(&eldenring::attach::InfiniteConsumables),
    Command::Toggle(&eldenring::attach::InfiniteArrows),
    Command::Toggle(&eldenring::attach::NoRuneLossOnDeath),
    Command::Toggle(&eldenring::attach::NoTimePassOnDeath),
    Command::Toggle(&eldenring::attach::SetRfbsOnLoad),
    Command::Toggle(&eldenring::attach::TorrentAnywhere),
    Command::Toggle(&eldenring::attach::TorrentNoDeath),
    Command::Option(OptCmd::F32(&eldenring::attach::FpsCap)),
    Command::Option(OptCmd::F32(&eldenring::attach::GameSpeed)),
    Command::Toggle(&eldenring::attach::DisableLogos),
    Command::Toggle(&eldenring::attach::MuteMusic),
    Command::Toggle(&eldenring::attach::DisableAreaWelcomeMessage),
    Command::Toggle(&eldenring::attach::StutterFix),
    Command::Toggle(&eldenring::attach::DisableAchievements),
    Command::Toggle(&eldenring::attach::MapInCombat),
    Command::Toggle(&eldenring::attach::TravelInDungeons),
    Command::Toggle(&eldenring::attach::DrawHitboxes),
    Command::Toggle(&eldenring::attach::ShowAllGraces),
    Command::Toggle(&eldenring::attach::ShowAllMaps),
    Command::Toggle(&eldenring::attach::DisableRoll),
    Command::Toggle(&eldenring::attach::DisableJump),
    Command::Toggle(&eldenring::attach::DisableBackstep),
];
