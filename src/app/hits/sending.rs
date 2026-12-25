//! Telling a web address about each hit that is counted.
use super::*;
use veyveytool_core::hits as core;
use veyveytool_hit_post::{Post, Sender};
use veyveytool_hits::Tally;

#[derive(Default)]
pub(super) struct Sending {
    pub settings: core::Sending,
    /// Started with the first hit.
    sender: Option<Sender>,
    problem: Option<String>,
}

impl Sending {
    pub fn is_on(&self) -> bool {
        !self.settings.address.is_empty()
    }

    /// Tell about the hit that was just counted.
    pub fn send(&mut self, game: &str, run: &Run, tally: &Tally) {
        if !self.is_on() {
            return;
        }
        let game = picker::game_name(game);
        let post = Post::of(&self.settings.user, &game, run, tally, core::timestamp());
        let Some(post) = post else {
            return;
        };
        if self.sender.is_none() {
            match Sender::start() {
                Ok(sender) => self.sender = Some(sender),
                Err(error) => self.problem = Some(format!("{error:#}")),
            }
        }
        if let Some(sender) = &self.sender {
            sender.send(&self.settings.address, post);
        }
    }

    fn problem(&mut self) -> Option<String> {
        let sent = self.sender.as_ref().and_then(Sender::problem);
        sent.or_else(|| self.problem.take())
    }
}

impl Desktop {
    pub(in crate::app) fn read_sending(&mut self) {
        match core::Sending::load() {
            Ok(settings) => self.hits.sending.settings = settings,
            Err(error) => {
                self.set_status(format!("Read where hits are sent: {error:#}"), true);
            }
        }
    }

    pub(in crate::app) fn set_sending(
        &mut self,
        change: impl FnOnce(&mut core::Sending),
        cx: &mut Context<Self>,
    ) {
        let was_on = self.hits.sending.is_on();
        let settings = &mut self.hits.sending.settings;
        change(settings);
        match settings.save() {
            Ok(()) if self.hits.sending.is_on() => {
                self.set_status("Hits are sent".into(), false);
            }
            Ok(()) if was_on => self.set_status("Hits aren't sent any more".into(), false),
            Ok(()) => {}
            Err(error) => self.set_status(format!("Save where hits are sent: {error:#}"), true),
        }
        cx.notify();
    }

    pub(super) fn tell_sending_problem(&mut self, cx: &mut Context<Self>) {
        if let Some(problem) = self.hits.sending.problem() {
            self.set_status(format!("Send the hit: {problem}"), true);
            cx.notify();
        }
    }
}
