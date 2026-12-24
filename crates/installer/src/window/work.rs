//! Runs the jobs off the UI thread and turns what they return into pages.
use super::page::{Job, Page, Progress};
use super::{Context, SetupWindow, Window};
use anyhow::Result;
use gpui_kit::TaskExt;
use std::ops::ControlFlow;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use veyveytool_installer::{Choices, Setup, import::Offer};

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
    import: Vec<String>,
    cancel: Arc<AtomicBool>,
}

impl Task {
    fn run(&self, job: Job, progress: &dyn Fn(Progress)) -> Result<Outcome> {
        match job {
            Job::Install => self.install(progress),
            Job::Search => self.setup.offers(&self.cancel).map(Outcome::Found),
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
            self.setup.offers(&self.cancel)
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
                    |offers| self.offer(offers),
                )
            }
            Ok(Outcome::Found(offers)) => self.offer(offers),
            Ok(Outcome::Imported(said)) => self.installed(Some(said.into())),
            Ok(Outcome::Opened) => return cx.quit(),
            Ok(Outcome::Uninstalled) => Page::Uninstalled,
            Err(error) => Page::failed(job, &error),
        };
        self.show(page, window, cx);
    }

    fn offer(&self, offers: Vec<Offer>) -> Page {
        if offers.is_empty() {
            return self.installed(None);
        }
        Page::Offers(offers.into_iter().map(|offer| (offer, true)).collect())
    }

    pub fn import_ticked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Page::Offers(offers) = &self.page {
            let ticked = offers.iter().filter(|(_, ticked)| *ticked);
            self.import = ticked.map(|(offer, _)| offer.id.clone()).collect();
            self.start(Job::Import, window, cx);
        }
    }
}
