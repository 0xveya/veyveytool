//! Runs the jobs off the UI thread and turns what they return into pages.
use super::offers;
use super::page::{Choice, Job, Page, Progress};
use super::{Context, SetupWindow, Window};
use anyhow::Result;
use gpui_kit::TaskExt;
use std::ops::ControlFlow;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use veyveytool_installer::{
    Choices, Setup,
    import::{Chosen, Offer},
};

/// Lets the bar fill up before it turns into a button.
const FILL: Duration = Duration::from_millis(450);

enum Outcome {
    Installed {
        version: String,
        /// What was found to import.
        offers: Result<Vec<Offer>>,
    },
    Found(Vec<Offer>),
    Imported(String),
    Opened,
    Uninstalled,
}

/// What a job works with.
struct Task {
    setup: Arc<Setup>,
    choices: Choices,
    import: Chosen,
    cancel: Arc<AtomicBool>,
}

impl Task {
    fn run(&self, job: Job, progress: &dyn Fn(Progress)) -> Result<Outcome> {
        match job {
            Job::Install => self.install(progress),
            Job::Search => self.setup.offers(None, &self.cancel).map(Outcome::Found),
            Job::Import => self
                .setup
                .import(&self.import, &mut |done, total| {
                    progress(Progress::Import { done, total });
                })
                .map(Outcome::Imported),
            Job::Open => self.setup.open().map(|()| Outcome::Opened),
            Job::Uninstall => self.setup.uninstall().map(|()| Outcome::Uninstalled),
        }
    }

    fn install(&self, progress: &dyn Fn(Progress)) -> Result<Outcome> {
        let update = self.setup.is_installed();
        let version = self.setup.install(self.choices, &mut |step| {
            progress(Progress::Install(step));
            if self.cancel.load(Ordering::Relaxed) {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        })?;
        // Whoever updates was asked the first time.
        let offers = if update {
            Ok(Vec::new())
        } else {
            self.setup.offers(None, &self.cancel)
        };
        Ok(Outcome::Installed { version, offers })
    }
}

impl SetupWindow {
    pub fn start(&mut self, job: Job, window: &mut Window, cx: &mut Context<Self>) {
        // The bar begins as the button it was and drains.
        self.filled.rest(1.);
        self.cancel = Arc::default();
        let progress = None;
        self.show(Page::Working { job, progress }, window, cx);

        let (sender, steps) = async_channel::unbounded();
        let task = Task {
            setup: self.setup.clone(),
            choices: self.choices,
            import: self.import.clone(),
            cancel: self.cancel.clone(),
        };
        let work = cx.background_executor().spawn(async move {
            task.run(job, &|progress| {
                let _ = sender.send_blocking(progress);
            })
        });
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(latest) = steps.recv().await {
                this.update(cx, |this, cx| {
                    if let Page::Working { progress, .. } = &mut this.page {
                        *progress = Some(latest);
                        cx.notify();
                    }
                })?;
            }
            let result = work.await;
            if result.is_ok() && !matches!(job, Job::Open | Job::Uninstall) {
                cx.background_executor().timer(FILL).await;
            }
            this.update_in(cx, |this, window, cx| {
                this.finished(job, result, window, cx);
            })
        })
        .detach_and_log_err(cx);
    }

    fn finished(
        &mut self,
        job: Job,
        result: Result<Outcome>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.cancel.load(Ordering::Relaxed) {
            cx.quit();
            return;
        }
        let page = match result {
            Ok(Outcome::Installed { version, offers }) => {
                self.version = version;
                offers.map_or_else(
                    |error| Page::failed(Job::Search, &error),
                    |offers| match offers.is_empty() {
                        true => self.installed(None),
                        false => Self::offer(offers),
                    },
                )
            }
            Ok(Outcome::Found(offers)) => Self::offer(offers),
            Ok(Outcome::Imported(said)) => self.installed(Some(said.into())),
            Ok(Outcome::Opened) => return cx.quit(),
            Ok(Outcome::Uninstalled) => Page::Uninstalled,
            Err(error) => Page::failed(job, &error),
        };
        self.show(page, window, cx);
    }

    fn offer(offers: Vec<Offer>) -> Page {
        let choices = offers.into_iter().map(|offer| Choice::new(offer, None));
        Page::Offers {
            choices: choices.collect(),
            problem: None,
        }
    }

    pub fn import_ticked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Page::Offers { choices, .. } = &self.page else {
            return;
        };
        self.import = Chosen::default();
        for choice in choices.iter().filter(|choice| choice.row.is_ticked) {
            self.import.ids.push(choice.id.clone());
            if choice.row.may_replace {
                self.import.replace.push(choice.id.clone());
            }
            if let Some(from) = &choice.from
                && !self.import.from.contains(from)
            {
                self.import.from.push(from.clone());
            }
        }
        self.start(Job::Import, window, cx);
    }

    /// Asks for a file or folder and lists what's in it too.
    pub fn choose(&mut self, is_folder: bool, window: &mut Window, cx: &mut Context<Self>) {
        let answer = cx.prompt_for_paths(offers::dialog(is_folder));
        let setup = self.setup.clone();
        cx.spawn_in(window, async move |this, cx| {
            let path = match answer.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Ok(None)) => None,
                Ok(Err(error)) => {
                    return this.update(cx, |this, cx| {
                        this.found(Err(format!("{error:#}")), cx);
                    });
                }
                Err(_) => None,
            };
            let Some(path) = path else { return Ok(()) };
            let from = path.clone();
            let search = cx
                .background_executor()
                .spawn(async move { setup.offers(Some(&from), &AtomicBool::new(false)) });
            let found = match search.await {
                Ok(offers) if offers.is_empty() => {
                    let name = path.file_name().unwrap_or(path.as_os_str());
                    Err(format!("Nothing to import in {}", name.to_string_lossy()))
                }
                Ok(offers) => {
                    let choices = offers.into_iter();
                    Ok(choices
                        .map(|offer| Choice::new(offer, Some(path.clone())))
                        .collect())
                }
                Err(error) => Err(format!("{error:#}")),
            };
            this.update(cx, |this, cx| this.found(found, cx))
        })
        .detach_and_log_err(cx);
    }

    fn found(&mut self, found: Result<Vec<Choice>, String>, cx: &mut Context<Self>) {
        let Page::Offers { choices, problem } = &mut self.page else {
            return;
        };
        *problem = None;
        match found {
            Ok(found) => {
                for new in found {
                    match choices.iter_mut().find(|choice| choice.id == new.id) {
                        Some(known) => known.row.is_ticked |= new.row.is_ticked,
                        None => choices.push(new),
                    }
                }
                self.scroll.scroll_to_bottom();
            }
            Err(error) => *problem = Some(error.into()),
        }
        cx.notify();
    }
}
