# SilkySouls feature coverage

Audit date: 2026-11-30. Reference: [SilkySouls 0f3a1d8926202358e0e15f37192638d40a1a5904](https://github.com/borgCode/SilkySouls/tree/0f3a1d8926202358e0e15f37192638d40a1a5904), the upstream HEAD when audited. The audit covers the XAML views, view models, services, settings/hotkey code, offset tables and embedded resources, rather than deriving coverage from the README or command count. Shilkey's MIT license is retained in [LICENSE.SilkySouls](src/resources/LICENSE.SilkySouls).

This is a backend inventory and frontend integration contract. An implemented binding does not establish that a frontend exposes the complete workflow, that every executable version was tested, or that every boss can be cleared immediately after a warp.

## Gameplay inventory

Source names below are under `SilkySouls/` at the reference revision. Symbols are public Rust bindings unless described as frontend work.

| Source | Feature or workflow | Backend mapping | Frontend responsibility |
| --- | --- | --- | --- |
| `PlayerViewModel`, `PlayerService`, `PlayerTab` | Current/max HP, set HP, heal, RTSR setup | `player::{Hp,MaxHp,Heal,Rtsr}` | Live values and edits; RTSR is floor(20% max) minus one. |
| Same | Stamina, restore spell casts, grant 10,000 souls | `player::{Stamina,RestoreCasts,GiveSouls}` | Controls and feedback. |
| Same | Soul level, all eight stats, humanity, souls, NG cycle | Stat commands, `player::{soul_level,Humanity,Souls,NewGame}` | Read/edit controls; stat changes call native level-up recalculation. |
| Same | No death, no damage, infinite stamina/goods/casts/durability/poise/arrows, one-shot, invisible, silent, no roll/backstep | Player flag commands; `utility::{InfiniteDurability,NoRoll}` | Reapply selected character flags on load. |
| Same | Break right-hand 1/2 or left-hand 1/2 weapon | `player::{WeaponSlot,break_weapon,BreakRightHand1,BreakRightHand2,BreakLeftHand1,BreakLeftHand2}` | Slot selector or four actions. The native inventory lookup selects the durability entry. |
| Same | Coordinates and two position slots | `travel::{position,set_position,save_position,restore_position}` and registered slot commands | Optional HP/SP snapshot: capture only when Include State is enabled; restore only when it is still enabled and the slot included state. Store this frontend state per attachment. |
| Same | Player animation speed, desired speed toggle, +/- hotkeys | `player::AnimationSpeed` | Toggle between 1.0 and the last desired modifier; +/-0.25 clamped to 0..10. This is animation speed. |
| Same, `GameTickService` | Heal over time | `player::{Hp,MaxHp}` | Every 64 ms, if HP < max, add floor(max * 0.033), clamped to max. |
| Same, `MainWindow.TryPublishNewGameStart` | Auto NG+6 option on a new game | `state::{snapshot,StateTracker}`, `player::NewGame` | Source actually writes **7**. Queue once on the new-game edge, apply when ready. Do not reinterpret the label as value 6. |
| `EnemyViewModel`, `EnemyService`, `EnemyTab` | Disable all AI, all no damage, all no death | `player::{DisableAi,AllNoDamage,AllNoDeath}` | Reapply on load; turn AllNoDamage off during unload and restore after fade-in. |
| Same | Stop Four Kings spawning, including toggling inside the arena | `utility::StopFourKings` | Native generator hook plus in-arena EMEVD generator-state update. |
| Same, `PlayerHitBehaviorService` | Negate enemy hits on player | `practice::NegateEnemyHits` | Enemy damage components are zeroed; this is distinct from player NoDamage. Seath's forced encounter and upstream special damage exclusions remain exempt. |
| Same | Heal living enemies when an enemy hits the player | `practice::{HealEnemiesOnHit,process_hits}` | Poll `process_hits()` serially every 64 ms. Dead enemies are skipped; second Bell Gargoyle restores to min(max HP,480), as upstream. |
| `TargetViewModel`, `TargetService`, `TargetTab` | Enable target options, lock-on capture, validation | `target::SaveTargetHook`, `target::pointer` | Enable/disable polling and hook. `attach()` enables capture by default. A stale/unloaded target produces an error. |
| Same | HP/max HP, kill, 25/50/75/100% presets, freeze HP, freeze AI, target animation speed | Target commands, including `TargetHp`, `TargetMaxHp`, `TargetKill`, `TargetHeal`, `TargetNoDamage`, `TargetDisableAi`, `TargetSpeed` | Percent presets are floor(max * percent /100); freeze HP uses NoDamage. Speed +/-0.25, clamped to 0..5. |
| Same, `ResistancesWindow` | Current/max poise, poise timer, poison/toxic/bleed values and immunities | `target::{resistances,Resistances,Resistance}` | Per-meter visibility, Show All and a popout/overlay. Immunity is explicit, not inferred from a large maximum. Auxiliary values are the game's remaining resistance counters. |
| Same | Enumerate and repeat target AI Acts; None/reset; preserve selection for matching battle goal | `target::{available_acts,battle_id,repeat_act,repeating_act}`, command `target-repeat-action` | Pass the actual Act label; `None` or command value 0 disables. Refresh on target change; empty lists are valid. Three native Lua hooks support scripted selection, with debug-force fallback. Warps disable repeat. |
| `TravelViewModel`, `TravelService`, `TravelTab` | All upstream destinations, grouped selection, cross-area search, warp selected, unlock bonfire warps | `resources::WARP_LOCATIONS`, `WarpLocation::warp`, `travel::{warp,warp_with_coords,UnlockBonfireWarps}` | Group/filter/search and selection; disable noclip before travel (backend also enforces this). See boss notes below. |
| `ItemViewModel`, `ItemService`, `ItemTab` | All upstream items, nine categories, category/cross-category search, quantity, upgrades and ten infusions | `resources::{ITEMS,ItemGroup}`, `Item::spawn_request`, `item::{Infusion,ItemSpawnRequest}` | Preserve category metadata; validate through the catalog request, then spawn. Pyromancy upgrades use 100-ID steps. |
| Same | Mass spawn a category | Catalog requests and `ItemSpawnRequest::spawn` | Serial, cancellable iteration. Upstream uses one of each weapon and each other item's stack size, with 10 ms between items. |
| Same | Auto spawn selected weapon on new game | `state::{snapshot,StateTracker}`, catalog spawn request | Select from Weapons; once per new-game edge, queue quantity 1, base upgrade/Normal infusion, apply when ready. |
| `UtilityViewModel`, `UtilityService`, `DebugDrawService`, `UtilityTab` | Hitboxes, sound view, event geometry | `debug_draw::{DrawHitboxes,DrawSoundView,DrawEvents}`, `utility::has_temporal_anti_aliasing` | Reapply draw choices on load. Explain the game's temporal-AA limitation when relevant; do not silently alter game quality settings. |
| Same | Noclip and speed, keyboard/controller vertical controls | `noclip::{NoClip,NoClipSpeed}` | Normal movement; Space/Ctrl or controller triggers for height. Preserve prior safety flags on disable. |
| Same | Death camera, visible dark areas | `utility::{DeathCam,set_visible_dark_areas,FilterOverride,Brightness}` | Visible-area preset sets filter override and RGB brightness 5.0; disable restores 1.0. |
| Same | Guaranteed BKH drop and Estus icon indicator | `utility::GuaranteedBkhDrop` | Reapply on load as desired. Backend changes lot weights and uses Lordvessel icon 2085 for the upstream indicator; disabling restores the captured original icon. |
| Same | Fix boss turning after loading a save | `utility::WarpHomePose` | Enable before entering the encounter. Source has offsets only for 1.03.0/1.03.1; older layouts return an explicit unavailable-feature error. |
| Same, `EzStateService`, `ShopParams` | Level up, attunement, weapon upgrade, armor upgrade, travel menu, bottomless box, feed, all 19 merchant ranges | Utility menu commands, `menu::{AttunementMenu,UpgradeWeaponMenu,UpgradeArmorMenu,SHOPS,open_shop}`, `Shop::open` | Menu buttons and merchant selector. Repair/sell helpers exist upstream but are not exposed by its Utility view; they are not extra advertised workflows. |
| `EventViewModel`, `EventService`, `EventTab`, `EventFlags` | Arbitrary get/set event flag and ON/OFF result, disable events | `event::{get_event,set_event,DisableEvents}` | Input/result controls; clear Disable Events on unload. Event stop is available on the verified 1.03.1 layout; other versions return an unavailable-feature error. |
| Same | Kalameet setup, both bells, Sen's gate, Lordvessel, drain New Londo, move Laurentius/Logan/Griggs to Firelink | Registered shortcut commands in `event` | Bell shortcuts also set Sen's flag when both bells are rung. Sen's animates its loaded door. Lordvessel removes the appropriate loaded golden barrier through EMEVD, including the Duke's flag. NPC moves take effect through normal game event evaluation/reload. |
| `SettingsViewModel`, `SettingsService`, `SettingsTab` | Fast quitout, quitout hotkey | `utility::{FastQuitout,Quitout}` | Expose and persist option. |

## App-only workflows

These belong to veyveytool rather than a process-memory library. They are explicit integration work, not evidence supplied by a command count.

- Global hotkey enable/disable, editable combinations, confirmation/cancel, duplicate-binding replacement, persistence, and foreground-game dispatch. The 23 source actions are: SavePos1, SavePos2, RestorePos1, RestorePos2, RTSR, NoDeath, OneShot, RestoreSpellCasts, ToggleSpeed, IncreaseSpeed, DecreaseSpeed, DisableAi, AllNoDeath, AllNoDamage, EnableTargetOptions, ShowAllResistances, FreezeHp, DisableTargetAi, IncreaseTargetSpeed, DecreaseTargetSpeed, NoClip, Warp and Quitout.
- Always on top, resistance popout, window geometry persistence, minimize/maximize/close, attachment status and disabled controls while unavailable. The source popout only stays above a windowed game.
- Category and destination search state, selected item/weapon/shop/destination, mass-spawn progress/cancel, saved HP/SP, desired speed, HOT and auto-start options.
- Sticky settings during load transitions. `Snapshot.loaded` matches the source's non-null player pointer. `Snapshot.ready` additionally requires MenuMan's loaded flag and no fade; apply queued character mutations on ready/faded-in. `Transitions.new_game` is emitted once on a loaded edge with 0 <= native game time <5000 ms. Reset the tracker and frontend attachment state on detach.
- Application version display and manual/automatic update checks are application infrastructure (`VersionChecker`), not DS1 memory features. An unused `GameLauncher` helper and unused service/debug methods are not user-facing workflows in the reference views.

## Event logging extension

The source Event tab edits flags; the reference `IEventLogReader` interface has no active logging UI implementation. Gubtool additionally provides `event::{StartEventLogger,Ds1EventLogger}` through the shared `EventLogger` contract: poll, duplicate toggle, exclude, clear and export.

Native writers serialize complete five-byte records and publish a wrapping monotonic count. Polling accepts a stable snapshot without locking game threads. A slow reader retains the newest 512 entries after overrun; visible history is capped at 5000. Timestamps reflect polling time. Clear advances the local cursor and preserves exclusions/duplicate preferences. Stopping capture leaves persistent cave code allocated, so in-flight calls do not jump into freed memory. Export filenames work on Windows as well as Unix.

## Validation and limits

Runtime validation uses the installed Steam DSR **1.03.1**, offline under Proton. Other supported layout tables are source-derived and have not been runtime-tested here. Hook installation validates displaced bytes and ownership before patching; no claim of testing those older binaries is made.

The upstream Disable Events field `DebugEventMan+0xdc` is incorrect for the installed 1.03.1 binary: it is a condition-list cursor initialized to -1, with native menu label `Cursol[%d]`. Unpacked constructor instructions at RVA `0x4ea9da` bind the actual `EventStop` control to byte `+0xf4`, initialized to zero at `0x4ea95e`; its native getter at `0x4ebb80` reads that byte. The binding uses `+0xf4` only for this verified layout and rejects other versions rather than writing an unverified cursor field. The EventMan singleton used for warps also follows the separate upstream EventMan table, not DebugEventMan.

- Actual native event writes, game-origin events, clear, deduplication, exclusion, export and stop/restart passed. Focused ring tests cover full laps, overwrite order and count wrap.
- The frontend's sole native actor verified event scheduling with the corrected EventStop binding on `ecf87375`. Sif was revived on the backed-up scratch state by clearing flag 5 and fully reloading the map before the fight. With the encounter active, Disable Events set `+0xf4` to 1 without changing the `+0xdc` cursor (`0xffffffff`). After a live target kill and eight seconds with the game in the foreground, a fresh flag read still returned false. Turning Disable Events off set `+0xf4` to 0; after another eight seconds, a fresh read returned the game's natural flag 5 as true. No flag writes occurred after the kill. This proves pause/resume of the scheduled defeat event, rather than only direct flag access.
- Same-area and cross-map catalog warps passed through the frontend actor after the EventMan correction in `014d704e`. The debug cursor and EventStop byte remained unchanged by those warps.
- Attunement, weapon upgrade, armor upgrade and merchant menus opened in game. A real merchant purchase changed Repair Powder held 0 to 1 and souls 10000 to 9500.
- Enemy-hit practice: with player NoDamage off, negate on retained 1100 HP through incoming attacks; switching negate off allowed HP to fall to 888. Native hit polling restored a live target from 20 to 102 HP. The callback is required for healing.
- Resistance reads distinguished immune Hellkite (999, explicit immunity) and nonimmune Sif (poison/toxic 320, bleed 200). Hellkite exported 13 Act labels and Artorias 14. Targets such as Sif may export no `_Act` labels.
- The frontend actor verified observable repeat behavior on fresh NG7 Artorias. A temporary OS observer sampled the captured NPC's actual animation ID every 10 ms through `read_i32(read_u64(read_u64(chrIns+0x68)+0x48)+0x80)`, the [DSR-Gadget current-animation chain](https://github.com/JKAnderson/DSR-Gadget/blob/4c34636694ead6c4812d223ea506d66f343b0d0b/DSR-Gadget/DSRHook.cs#L56). It used only `process_vm_readv`, with no new hook or game writes; the NPC pointer and 7359 HP stayed constant. Act 1 produced three fresh attack-3000 openers at monotonic seconds 22205.355, 22212.580 and 22222.303; Act 2 produced attack-3002 openers at 22227.489, 22232.758 and 22241.110. Random combo followups remained present, as expected from the [Artorias Lua reference](https://github.com/Grimrukh/SoulsAI/blob/0dcd0c400e88c26c9367fa840793a5ac668090ac/ai_scripts/m12_01_00_00/410000_battle.lua#L164). Selecting None allowed the queued combo to finish and restored varied animations including 3003, 3000 and 3009. This establishes the selected Act 1/Act 2/None behavior on this encounter, not every Act or boss. The cave's HISTORY and COUNT fields are Lua opcode/comparison bookkeeping, not an executed-Act log.
- Sif was already defeated in the user's save. For testing only, its defeat flag was reset on the backed-up scratch state and the map reloaded. After triggering the real encounter, setting live target HP to zero produced the death sequence, 40000 souls and the game's natural defeat flag 5. The immediate read was still false: wait for death/event completion before warping away.
- Corrected Pyromancy Flame +3 request ID 1330300 produced the actual Pyromancy Flame+3 acquisition dialog.
- A fresh Warrior produced one new-game edge at native time 0, followed by ready at 1728 ms; the test client then applied NG value 7 and displayed one Uchigatana acquisition. This validates the public boundary and lifecycle, not the frontend integration.
- The new Sanctuary Guardian fog destination produced the Traverse prompt, active encounter and natural defeat flag 11210000. The new Asylum Demon balcony destination was tested on that fresh NG7 character, produced the active encounter with 2743 target HP, and a native target kill produced natural defeat flag 16.
- Boss warps now stand in front of each boss's fog gate, facing it, or at the equivalent entry where there is no ordinary fog: Sif's Crest of Artorias door, the Asylum hall floor that collapses into Stray Demon's pit, and the Four Kings fog before the Abyss. Positions come from the 1.03.1 MSB boss fog-wall regions plus each fog's entry-trigger and move-target regions, which give the approach side. Each entry's `bonfire` (the last bonfire set by the warp, used by Homeward Bone) is the bonfire rested at before that boss. Arrival in front of the fog and the Homeward Bone return were checked live in 1.03.1. The Asylum Demon balcony fog and the Seath Crystal Cave fog appear only after their scripted first encounters, so a save that skipped those shows no fog at those spots.
- The game was quit to title and closed. The newer baseline save was restored and hash-verified as `b98a15735975705f19b6c09bec4b82457e9cb64a6f932b033c97b094f2cca108`. Both durable backups remain intact.
- Build/lint and narrow tests supplement runtime checks; they do not prove all boss phases, every merchant inventory, every Act or the untested older game versions. No complete fresh-save game clear or ending is claimed by this backend audit.

The test baseline is preserved separately from the older backup. The newer pre-audit save must be restored only after the game process exits, and its hash verified. The frontend/demo handoff must retain the same baseline and use a separate fresh test character/save.


## Boss demo routing

All 24 upstream Boss entry names remain verbatim (including `Pricilla` and `Quelagg`); their coordinates and bonfires were corrected to the pre-fog positions described under Validation and limits. Two additional tested entries cover Asylum Demon and Sanctuary Guardian, giving 26 Boss entries and 78 destinations total. Their coordinates were derived from the installed 1.03.1 map regions and adjusted above the floor, then tested in game. A region center alone is not a safe spawn point: a test-only Artorias region-center teleport went below the walkable surface and was recovered; that point was not added to the catalog.

The event and phase notes below come from [vanilla DSR events at e6de1b79370755152f4f89c4a106a2d67c9ae674](https://github.com/Grimrukh/soulstruct-vanilla/tree/e6de1b79370755152f4f89c4a106a2d67c9ae674/darksouls1r/events), cross-checked against the installed map regions. **Live** identifies routes/defeat outcomes checked in this audit; other approach descriptions are source/geometry guidance requiring rehearsal. No untested entry is described as a ready-to-fight arrival. Defeat flags are read-only proof points for the demo, not substitutes for defeating the boss.

| Catalog entry | Approach and trigger | Boss entity / natural defeat flag | Phase or demo constraint |
| --- | --- | --- | --- |
| Asylum Demon | Before the upper balcony fog, added; fresh-save encounter checked live. Drop into the room if needed. | 1810800 / 16 | Initial roof-drop setup uses region 1812996 and flag 11810310; wait for its animation. NG7 target had 2743 HP. |
| Sanctuary Guardian | Added fog arrival; E Traverse, then enter region 1212886. Live. | 1210800 / 11210000 | No prerequisite defeat flag was edited. |
| Artorias | In front of the fog; traverse and enter 1212896. Live encounter/defeat. | 1210820 / 11210001 | First entry has a cutscene (11210030); do not warp away during death. |
| Bed of Chaos | Before fog/slide; continue into the arena. | root 1410800; health bar 1410802 / 10 | Multipart encounter; breaking branches and reaching the core is different from killing a visible appendage. Full phase clear not tested here. |
| Bell Gargoyles | Before rooftop fog. | 1010800 and 1010801 / 3 | Both enemies must die. Second gargoyle starts below its maximum HP. |
| Butterfly | Bridge approach; traverse its fog, then enter the fight region. | 1200801 / 11200900 | Flying target and landing windows; do not confuse it with Sif's entity. |
| Capra Demon | Before lower-Burg fog; descend/approach the gate. | 1010750 / 11010902 | Dogs are separate targets. |
| Ceaseless | Before fog; enter and approach the encounter trigger/altar. | 1410600 / 11410900 | Passive opening and its altar/attack trigger need rehearsal on a fresh save. |
| Centipede | Before fog. | 1410700 / 11410901 | Lava and detached body parts are separate hazards/targets. |
| Firesage | Before the Demon Firesage gate (1412411); use the loaded region's floor. | 1410400 / 11410410 | Lordvessel/golden-barrier progress can affect access. |
| Four Kings | In front of the fog before the Abyss, not the Abyss floor. | aggregate 1600800 / 13 | Equip Covenant of Artorias (ring 2200). Individual kings refer damage to a hidden aggregate. Directly zeroing one king does not prove aggregate defeat. StopFourKings affects the generator, not the boss root. |
| Gaping Dragon | Upper arena approach before the encounter. | 1000800 / 2 | Enter the cutscene/battle trigger; channeler and adds are separate. |
| Gwyndolin | Very close to the fog entrance. | 1510650 / 11510900 | Access/hostility and the ring/statue setup still matter on a fresh save. |
| Gwyn | Before the Kiln fog. | 1800800 / 15 | A defeat is not an ending; see ending steps below. |
| Iron Golem | Before fog. | 1500800 / 11 | Wait for the fall/death sequence and natural flag; warp arrival does not defeat it. |
| Kalameet | Valley approach, not the ground-fight trigger. | 1210401 / 11210005 | `UnlockKalameet` sets the source setup flags; enter the correct ground-fight region/collision. Flying presentation and grounded fight differ. |
| Manus | Before fog. | 1210840 / 11210002 | Traverse and enter the battle region; first entry can play a cutscene. |
| Nito | Before fog/drop. | 1310800 / 7 | Drop and allow the encounter to start; skeleton targets are separate. |
| Ornstein and Smough | Before fog. | phase one 1510800/1510810; super 1510801/1510811 / 12 | Kill one phase-one boss, wait for the super phase, then kill the active super target. One phase-one death is not a boss clear. |
| Pinwheel | Before fog/drop. | 1300800 / 6 | Clones are not the root target. |
| Pricilla | Before the arena entrance. | 1100160 / 4 | Priscilla begins passive; provoke the fight and account for invisibility. |
| Quelagg | Before fog. | 1400800 / 9 | Quelaag's defeat and ringing her bell are separate workflows. |
| Seath | Crystal Cave approach, before the final encounter. | final 1700800 / 14 | The archives' first Seath is 1700700, not the final boss. Destroy crystal object 1701800 and wait for immunity removal; this was not rehearsed here. |
| Sif | At the boss gate behind the Crest of Artorias door. Live route/defeat checked after temporary revival on the backed-up scratch state. | 1200800 / 5 | Fresh first entry has a sword/cutscene trigger; later entry still needs region 1202996. Merely teleporting next to Sif bypasses that trigger. |
| Stray Demon | Asylum hall before the floor-collapse spot, not the basement arena. | 1810810 / 11810900 | Return-state floor collapse and a drop to the basement are required. Asylum Demon is a separate encounter. |
| Taurus Demon | Tower before fog/bridge. | 1010700 / 11010901 | Advance far enough along the bridge for its jump-in; tower archers are separate enemies. |

For normal progression, `PlaceLordvessel` is not the same as offering all Lord Souls. The native vessel script consumes goods 2500..2503 and sets 11800201..11800204 before opening the Kiln. Catalog travel can bypass traversal for a practice demo; disclose that shortcut rather than presenting it as ordinary progression.

After Gwyn's real defeat, the source waits two seconds before enabling bonfire object 1801950. Interact with it to run ending event 20/cutscene 180000, or leave arena region 1802990 within the Kiln to run event 21/cutscene 180001. Both increment the native NG cycle. Verify the actual cutscene/transition and resulting game state. This audit has not completed either ending on the fresh character.

Loading, first-entry cutscenes, phase changes and death sequences consume real time. A five-minute all-boss/ending result is not established by these bindings. Keep real elapsed time visible in the final recording and label any cuts or acceleration.
