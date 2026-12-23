//! Remote help: a family member asks from their app, the person here presses Yes, and only then does
//! RustDesk switch on, for this visit (win/gate.rs). A bar with a Stop button stays up while they're in.
//!
//! Two things are decided on this PC and nowhere else, so breaking into the server isn't enough: letting
//! someone in, and "connect when nobody's here" (`remote_unattended`, set only by a Yes on this screen).

use super::*;
use crate::win::gate;

/// How long the card waits for an answer (the server gives up a little later).
const ASK_LIMIT: Duration = Duration::from_secs(110);
/// With nobody asked, they still hear it coming.
const NOTICE: Duration = Duration::from_secs(8);

#[derive(Clone)]
pub(super) struct Visit {
    id: i64,
    who: String,
    /// RustDesk is on (before that: asking, or starting it)
    open: bool,
}

fn name_of(msg: &Value) -> String {
    let who: String = msg.get("from").and_then(Value::as_str).unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ").chars().take(40).collect();
    if who.is_empty() { "?".into() } else { who }
}

impl Core {
    pub(super) fn on_help_message(self: &Arc<Self>, kind: &str, msg: &Value) {
        let me = self.clone();
        let id = msg.get("id").and_then(Value::as_i64).unwrap_or(0);
        let who = name_of(msg);
        match kind {
            "help_ask" => {
                // a new request replaces the one before (the server has ended that already)
                self.st.lock().visit = Some(Visit { id, who: who.clone(), open: false });
                thread::spawn(move || me.let_in(id, who));
            }
            "help_end" => {
                if self.st.lock().visit.as_ref().is_some_and(|v| v.id == id) {
                    thread::spawn(move || me.end_visit(false));
                }
            }
            "unattended" => {
                let on = msg.get("on").and_then(Value::as_bool).unwrap_or(false);
                thread::spawn(move || me.set_unattended(on, who));
            }
            _ => {}
        }
    }

    fn visit_is(&self, id: i64) -> bool {
        self.st.lock().visit.as_ref().is_some_and(|v| v.id == id)
    }

    /// Tell the server how a request went. False if it wouldn't have it (too late, cancelled) or is offline.
    fn answer_visit(&self, body: Value) -> bool {
        let Some(r) = crate::remote::Remote::current() else { return false };
        match crate::remote::block_on(r.help_answer(body)) {
            Ok(()) => true,
            Err(e) => {
                log::info!("remote help answer not taken: {e}");
                false
            }
        }
    }

    /// A Yes/No card that isn't part of a question to Alo. Pressed, never spoken: a voice on the phone or
    /// the television must not be able to say yes. None: no answer.
    fn ask_card(self: &Arc<Self>, title: String, description: String, yes: String, say: &str, gone: impl Fn() -> bool) -> Option<bool> {
        let until = Instant::now() + ASK_LIMIT;
        while self.st.lock().confirm.is_some() {
            if gone() || Instant::now() > until {
                return None; // Alo is asking something else; the family can try again
            }
            thread::sleep(Duration::from_millis(300));
        }
        let (tx, rx) = crossbeam_channel::bounded::<bool>(2);
        self.st.lock().confirm = Some(tx);
        self.update_panel(|p| {
            p.confirm = Some(ConfirmSnap { description, allow_voice: false, title: Some(title), yes: Some(yes) });
            p.visible = true;
        });
        self.speaker.say(say);
        let answer = loop {
            match rx.recv_timeout(Duration::from_millis(200)) {
                Ok(a) => break Some(a),
                Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break Some(false),
                Err(_) if gone() || Instant::now() > until => break None,
                Err(_) => {}
            }
        };
        self.st.lock().confirm = None;
        self.update_panel(|p| {
            p.confirm = None;
            if p.text.is_empty() && p.status.is_empty() {
                p.visible = false;
            }
        });
        answer
    }

    fn tell(&self, line: &str) {
        self.show_answer(line);
        self.speaker.say(line);
    }

    fn let_in(self: &Arc<Self>, id: i64, who: String) {
        let say = |k: &str| tf(k, &[("who", &who)]);
        log::info!("remote help: asked");
        if !gate::available() {
            self.answer_visit(json!({"id": id, "state": "unavailable"}));
            self.st.lock().visit = None;
            return;
        }
        if self.cfg.read().remote_unattended {
            self.tell(&say("help_coming"));
            thread::sleep(NOTICE);
        } else {
            let answer = self.ask_card(say("help_title"), say("help_ask"), t("help_yes"), &say("help_say"), || !self.visit_is(id));
            if answer != Some(true) {
                log::info!("remote help: {}", if answer.is_some() { "they said no" } else { "no answer" });
                if self.visit_is(id) {
                    self.st.lock().visit = None;
                    self.answer_visit(json!({"id": id, "state": if answer.is_some() { "declined" } else { "no_answer" }}));
                    if answer.is_some() {
                        self.tell(&say("help_declined"));
                    }
                }
                return;
            }
        }
        if !self.visit_is(id) {
            return; // cancelled meanwhile
        }
        self.show_status(&t("help_opening"));
        let opened = gate::open(|| !self.visit_is(id));
        self.update_panel(|p| p.status.clear());
        match opened {
            Ok((rustdesk_id, password)) => {
                let sent = self.visit_is(id)
                    && self.answer_visit(json!({"id": id, "state": "open", "rustdesk_id": rustdesk_id, "password": password}));
                if !sent {
                    gate::close();
                    if self.visit_is(id) {
                        self.st.lock().visit = None;
                    }
                    return;
                }
                if let Some(v) = self.st.lock().visit.as_mut().filter(|v| v.id == id) {
                    v.open = true;
                }
                log::info!("remote help: on");
                self.logbook.add("family_help", json!({ "who": who }));
                self.show_help_bar();
                self.tell(&say("help_on"));
                // RustDesk goes off by itself after a while; take the bar down when it does
                while self.visit_is(id) {
                    thread::sleep(Duration::from_secs(5));
                    if self.visit_is(id) && !gate::is_on() {
                        self.end_visit(true);
                    }
                }
            }
            Err(e) => {
                log::warn!("remote help didn't start: {e}");
                if self.visit_is(id) {
                    self.st.lock().visit = None;
                    self.answer_visit(json!({"id": id, "state": "failed"}));
                    self.tell(&say("help_failed"));
                }
            }
        }
    }

    /// The Stop button on the bar, "Turn Alo off", the family leaving, or RustDesk having stopped.
    pub fn end_visit(self: &Arc<Self>, tell_server: bool) {
        let Some(v) = self.st.lock().visit.take() else { return };
        self.show_help_bar();
        gate::close();
        if tell_server {
            self.answer_visit(json!({"id": v.id, "state": "ended"}));
        }
        if v.open {
            log::info!("remote help: off");
            self.tell(&tf("help_off", &[("who", &v.who)]));
        }
    }

    /// Someone is connected, or may be.
    pub(super) fn visit_open(&self) -> bool {
        self.st.lock().visit.as_ref().is_some_and(|v| v.open)
    }

    /// Put the bar up or take it down, unless the listening pill is using the same place.
    fn show_help_bar(&self) {
        let state = self.ui.lock().pill.state;
        if matches!(state, "off" | "" | "help") {
            self.set_pill("off"); // becomes "help" while a visit is open
        }
    }

    fn set_unattended(self: &Arc<Self>, on: bool, who: String) {
        if on && !gate::available() {
            return self.report_remote();
        }
        if on && !self.cfg.read().remote_unattended {
            let say = |k: &str| tf(k, &[("who", &who)]);
            if self.ask_card(say("unattended_title"), say("unattended_ask"), t("unattended_yes"), &say("unattended_say"), || false) != Some(true) {
                return self.report_remote();
            }
        }
        {
            let mut c = self.cfg.write();
            c.remote_unattended = on;
            let _ = config::save(&c);
        }
        log::info!("remote help without a yes: {on}");
        self.report_remote();
    }

    /// Whether remote help is here, and whether it needs a Yes, for the family app.
    pub(super) fn report_remote(&self) {
        let Some(r) = crate::remote::Remote::current() else { return };
        let data = json!({"available": gate::available(), "unattended": self.cfg.read().remote_unattended});
        if let Err(e) = crate::remote::block_on(r.report("remote", data)) {
            log::info!("couldn't report remote help: {e}");
        }
    }
}
