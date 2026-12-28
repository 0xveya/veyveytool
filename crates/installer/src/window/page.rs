//! The steps of setup, and what each of them says.
use super::mascot::Mood;
use super::offers::Row;
use gpui_kit::SharedString;
use std::path::PathBuf;
use veyveytool_installer::{Step, import::Offer};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Job {
    Install,
    /// Looks for what can be imported.
    Search,
    /// Takes over what other tools have.
    Import,
    Open,
    Uninstall,
}

/// How far a [`Job`] is.
#[derive(Clone, Debug)]
pub enum Progress {
    Install(Step),
    Import { done: usize, total: usize },
}

/// Something that can be imported.
pub struct Choice {
    pub id: String,
    /// The file or folder it's in, if that was chosen.
    pub from: Option<PathBuf>,
    pub row: Row,
}

impl Choice {
    pub fn new(offer: Offer, from: Option<PathBuf>) -> Self {
        let lines = |lines: Vec<String>| lines.into_iter().map(Into::into).collect();
        let row = Row {
            title: offer.title.into(),
            detail: offer.detail.into(),
            brings: lines(offer.brings),
            replaces: lines(offer.replaces),
            left: lines(offer.left),
            is_ticked: !offer.is_guess,
            ..Row::default()
        };
        let id = offer.id;
        Self { id, from, row }
    }
}

pub enum Page {
    Start {
        installed: bool,
    },
    /// A veyveytool from elsewhere is in the way.
    ConfirmReplace {
        file: SharedString,
    },
    ConfirmUninstall,
    Working {
        job: Job,
        progress: Option<Progress>,
    },
    Offers {
        choices: Vec<Choice>,
        /// Why nothing came of the last file or folder.
        problem: Option<SharedString>,
    },
    Installed {
        version: String,
        imported: Option<SharedString>,
    },
    Uninstalled,
    Failed {
        job: Job,
        message: SharedString,
    },
}

/// What the download takes of the progress bar.
const DOWNLOAD: f32 = 0.95;

impl Page {
    pub fn failed(job: Job, error: &anyhow::Error) -> Self {
        let message = format!("{error:#}").into();
        Self::Failed { job, message }
    }

    pub fn mood(&self) -> Mood {
        match self {
            Self::Start { .. } | Self::Offers { .. } => Mood::Idle,
            Self::ConfirmReplace { .. } | Self::ConfirmUninstall => Mood::Worried,
            Self::Working { .. } => Mood::Hopping,
            Self::Installed { .. } => Mood::Cheering,
            Self::Uninstalled => Mood::Asleep,
            Self::Failed { .. } => Mood::Dizzy,
        }
    }

    pub fn is_working(&self) -> bool {
        matches!(self, Self::Working { .. })
    }

    /// How large the mascot's stage is. It makes room for what may be long.
    pub fn stage(&self) -> f32 {
        match self {
            Self::ConfirmReplace { .. } | Self::Offers { .. } | Self::Failed { .. } => 0.62,
            Self::Installed {
                imported: Some(_), ..
            } => 0.85,
            _ => 1.,
        }
    }

    /// How much of the work is done, from 0 to 1.
    pub fn done(&self) -> f32 {
        let Self::Working {
            progress: Some(progress),
            ..
        } = self
        else {
            return 0.;
        };
        let share = |done: f64, total: f64| (done / total.max(1.)).min(1.) as f32;
        match progress {
            Progress::Install(Step::Downloading { bytes, total, .. }) => {
                share(*bytes as f64, *total as f64) * DOWNLOAD
            }
            Progress::Install(Step::Installing { .. }) => 1.,
            Progress::Import { done, total } => share(*done as f64, *total as f64),
        }
    }

    pub fn title(&self) -> SharedString {
        match self {
            Self::Start { .. } => "veyveytool".into(),
            Self::ConfirmReplace { .. } => "Replace the other veyveytool?".into(),
            Self::ConfirmUninstall => "Uninstall veyveytool?".into(),
            Self::Working { job, progress } => match (job, progress) {
                (Job::Uninstall, _) => "Uninstalling".into(),
                (Job::Search, _) => "Looking for settings".into(),
                (Job::Import, _) => "Importing".into(),
                (Job::Open, _) => "Opening veyveytool".into(),
                (_, Some(Progress::Install(Step::Downloading { version, .. }))) => {
                    format!("Downloading {version}").into()
                }
                (_, Some(Progress::Install(Step::Installing { version }))) => {
                    format!("Installing {version}").into()
                }
                _ => "Connecting".into(),
            },
            Self::Offers { choices, .. } if choices.is_empty() => "Nothing to import".into(),
            Self::Offers { .. } => "Bring these along?".into(),
            Self::Installed { version, .. } => format!("veyveytool {version} is ready").into(),
            Self::Uninstalled => "veyveytool is uninstalled".into(),
            Self::Failed { job, .. } => match job {
                Job::Install => "Couldn't install veyveytool".into(),
                Job::Search => "Couldn't look for settings".into(),
                Job::Import => "Couldn't import everything".into(),
                Job::Open => "Couldn't open veyveytool".into(),
                Job::Uninstall => "Couldn't uninstall veyveytool".into(),
            },
        }
    }

    /// How far the work is in numbers, no further than the bar is `filled`.
    pub fn amount(&self, filled: f32) -> Option<String> {
        let Self::Working { progress, .. } = self else {
            return None;
        };
        match progress {
            Some(Progress::Install(Step::Downloading { bytes, total, .. })) if *total > 0 => {
                let shown = (filled / DOWNLOAD).clamp(0., 1.) as f64 * *total as f64;
                Some(megabytes((*bytes).min(shown as u64), *total))
            }
            Some(Progress::Import { done, total }) if *total > 0 => {
                let shown = (filled * *total as f32).round() as usize;
                Some(format!("{} of {total}", (*done).min(shown)))
            }
            _ => None,
        }
    }
}

fn megabytes(bytes: u64, total: u64) -> String {
    let megabytes = |bytes: u64| bytes as f64 / 1e6;
    format!(
        "{:.1} of {:.1} MB",
        megabytes(bytes.min(total)),
        megabytes(total)
    )
}

#[cfg(test)]
mod tests {
    use super::{Job, Page, Progress, Step, megabytes};

    #[test]
    fn sizes_have_one_decimal() {
        assert_eq!(megabytes(0, 96_040_000), "0.0 of 96.0 MB");
        assert_eq!(megabytes(41_260_000, 96_040_000), "41.3 of 96.0 MB");
    }

    #[test]
    fn numbers_never_run_ahead_of_the_bar_or_the_work() {
        let downloading = |bytes| Page::Working {
            job: Job::Install,
            progress: Some(Progress::Install(Step::Downloading {
                version: "1".into(),
                bytes,
                total: 100_000_000,
            })),
        };
        // The bar is still full from the button it was.
        let amount = |bytes, filled| downloading(bytes).amount(filled).unwrap();
        assert_eq!(amount(0, 1.), "0.0 of 100.0 MB");
        assert_eq!(amount(100_000_000, 0.475), "50.0 of 100.0 MB");
        assert_eq!(downloading(100_000_000).done(), 0.95);

        let importing = Page::Working {
            job: Job::Import,
            progress: Some(Progress::Import {
                done: 12,
                total: 48,
            }),
        };
        assert_eq!(importing.done(), 0.25);
        assert_eq!(importing.amount(0.25).unwrap(), "12 of 48");
        assert_eq!(importing.amount(0.).unwrap(), "0 of 48");
    }
}
