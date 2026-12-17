use {
    crate::{chr_ins::ChrIns, offsets::code_cave::misc_cave::CaveAddr, pointer_cache::ResolvedPtr},
    std::sync::LazyLock,
    veyveytool_game::obj_ref::{
        ObjGuard, ObjRef, ObjUpdater, PlayerPointerType, TargetPointerType,
    },
    veyveytool_memory::sys::{read_pointer, sys_error::SysResult, write_address},
};

pub struct PlayerUpdater;
type Player = ObjRef<ChrIns, PlayerPointerType, PlayerUpdater>;
pub static PLAYER: LazyLock<Player> = LazyLock::new(Player::new);

pub fn player() -> SysResult<ObjGuard<'static, ChrIns>> {
    PLAYER.obj()
}

impl ObjUpdater<ChrIns> for PlayerUpdater {
    fn update(obj_ins: &mut Option<ChrIns>) {
        let ptr = ResolvedPtr::PlayerIns.get();

        match ptr {
            Ok(pointer) => {
                if pointer.address != 0 {
                    *obj_ins = Some(ChrIns::new(pointer));
                } else {
                    *obj_ins = None;
                }
            }
            Err(_) => {
                *obj_ins = None;
            }
        }
    }
}

pub struct TargetUpdater;
type Target = ObjRef<ChrIns, TargetPointerType, TargetUpdater>;
pub static TARGET: LazyLock<Target> = LazyLock::new(Target::new);

pub fn target() -> SysResult<ObjGuard<'static, ChrIns>> {
    TARGET.obj()
}

impl ObjUpdater<ChrIns> for TargetUpdater {
    fn update(obj_ins: &mut Option<ChrIns>) {
        match read_pointer(CaveAddr::SavedTargetPointer) {
            Ok(new_target) => {
                let is_same_target = obj_ins.as_ref().is_some_and(|chr| chr.base == new_target);

                if !is_same_target {
                    if new_target != 0 {
                        *obj_ins = Some(ChrIns::new(new_target))
                    } else {
                        *obj_ins = None;
                    }
                }
            }
            Err(_) => {
                *obj_ins = None;
            }
        }
    }
}

pub fn clear_target() {
    let _ = write_address(CaveAddr::SavedTargetPointer, 0x0);
    *TARGET
        .obj_ins
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
}
