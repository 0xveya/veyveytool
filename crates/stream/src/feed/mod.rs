//! Every kind of page gets its data the way it knows it.
mod ahc;
mod hcm;

use crate::Scene;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Feed {
    /// Our own: the scene as it is.
    #[default]
    Own,
    AutoHitCounter,
    HitCounterManager,
    PeepoRun,
}

impl Feed {
    /// Tells by its text what a page was made for.
    pub fn guess(page: &str) -> Option<Self> {
        let has = |text: &str| page.contains(text);
        if has("veyveytool.listen") {
            Some(Self::Own)
        } else if has("WebSocket") && (has(":16200") || has("isParent")) {
            Some(Self::AutoHitCounter)
        } else if has("DoVisualUpdate") || has("HitCounter.html") {
            Some(Self::HitCounterManager)
        } else {
            None
        }
    }

    /// The script that is put in front of the page's own.
    pub(crate) fn script(self) -> &'static str {
        match self {
            Self::Own | Self::PeepoRun => "",
            Self::AutoHitCounter => include_str!("../../web/ahc.js"),
            Self::HitCounterManager => include_str!("../../web/hcm.js"),
        }
    }

    pub(crate) fn data(self, scene: &Scene, style: &Value, now_ms: u64) -> Value {
        match self {
            Self::Own | Self::PeepoRun => json!({ "scene": scene, "style": style }),
            Self::AutoHitCounter => ahc::data(scene, style),
            Self::HitCounterManager => hcm::data(scene, style, now_ms),
        }
    }

    /// A file of the tool's that isn't in the page's folder.
    pub(crate) fn file(
        self,
        name: &str,
        scene: &Scene,
        style: &Value,
        now_ms: u64,
    ) -> Option<String> {
        (self == Self::HitCounterManager && name == hcm::FILE)
            .then(|| hcm::file(&self.data(scene, style, now_ms)))
    }
}
