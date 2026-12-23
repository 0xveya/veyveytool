//! The battle script the AI views read, with the encounter it belongs to.
use super::*;
use veyveytool_inspector::Script;

#[derive(Clone, Copy)]
pub(super) struct ScriptRef<'a> {
    pub title: Title,
    pub data: &'a Arc<EnemyData>,
    pub index: usize,
}

impl<'a> ScriptRef<'a> {
    pub fn get(self) -> &'a Script {
        &self.data.scripts[self.index]
    }

    pub fn at(self, index: usize) -> Self {
        Self { index, ..self }
    }

    /// Names as `function` sees them, or script-wide ones without it.
    pub fn scope(self, function: Option<usize>) -> veyveytool_labels::Scope {
        labels::scope(self.title, self.data, self.index, function)
    }

    /// Names as the function that picks acts sees them.
    pub fn act_scope(self) -> veyveytool_labels::Scope {
        self.scope(self.get().activate())
    }

    /// Dark Souls II's ezstate AI: state groups instead of Lua and acts.
    pub fn is_state_machine(self) -> bool {
        self.get().file.ends_with(".esd")
    }
}
