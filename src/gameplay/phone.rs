//! The phone: contacts, text messages with replies, incoming and outgoing calls, scheduled
//! messages and the list of apps the phone UI shows.
//!
//! The `contacts` key of the gameplay definitions takes either a list (or id-keyed object) of
//! contacts, or an object with `contacts`, `scheduled` and `apps`:
//!
//! ```json
//! {"contacts": {
//!   "contacts": [
//!     {"id": "ruth", "name": "Ruth", "number": "555-0142", "portrait": "ui/ruth.png",
//!      "call_actions": [
//!        {"if": {"mission": "meet_contact", "state": "done"}, "lines": ["Good work. Lay low."]},
//!        {"lines": ["Meet me at the diner."], "actions": [{"do": "start_mission", "mission": "meet_contact"}]}]},
//!     {"id": "fixer", "name": "The Fixer", "hidden": true}
//!   ],
//!   "scheduled": [
//!     {"id": "ruth_hello", "from": "ruth", "text": "Call me when you land.", "when": {"flag": "arrived"},
//!      "replies": [{"text": "On my way", "actions": [{"do": "set", "var": "ruth_waiting", "value": true}]}]},
//!     {"id": "morning_news", "from": "news", "text": "Traffic is bad today.", "at_hour": 8, "once": false}
//!   ],
//!   "apps": ["map", "contacts", "messages", "camera", "bank"]
//! }}
//! ```
//!
//! Hidden contacts appear after a `contact` action (`{"do": "contact", "contact": "fixer"}`).
//! Calling a contact runs the first `call_actions` entry whose `if` holds: its `lines` become
//! `phone_line` events and its `actions` run; with no match nobody answers. Incoming calls (the
//! `call` action) ring until the player answers or declines (ops `phone_answer`,
//! `phone_decline`); answering plays the lines and then runs the call's `then` actions. A text's
//! replies run their actions when the player picks one (`phone_reply`).
//!
//! Actions the phone has to run wait in `pending` and run in `Phone::tick` (which the framework
//! calls with the whole `Gameplay`) or at once in the ops. [`phone_tick`] is the same as the
//! framework's take-out-and-tick, for glue that wants a single call.
//!
//! Events: `text_received`, `text_replied`, `call_incoming`, `call_answered`, `call_declined`,
//! `call_ended`, `phone_line`, `contact_unlocked`.

use super::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

/// Messages kept in the inbox (the oldest read ones go first).
const MAX_INBOX: usize = 300;
const MAX_LOG: usize = 100;
const MAX_RINGING: usize = 8;
const MAX_PENDING: usize = 64;

/// One reply the player may send to a text.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Reply {
    pub text: String,
    #[serde(default)]
    pub actions: Vec<Action>,
}

/// One possible outcome of calling a contact.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CallBranch {
    #[serde(rename = "if", skip_serializing_if = "Option::is_none")]
    pub cond: Option<Cond>,
    pub lines: Vec<String>,
    pub actions: Vec<Action>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ContactDef {
    pub id: String,
    pub name: String,
    pub number: String,
    pub portrait: String,
    /// Not in the contact list until unlocked.
    pub hidden: bool,
    pub call_actions: Vec<CallBranch>,
}

/// A message scheduled to arrive when a condition holds or at an hour of the day.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScheduledDef {
    pub id: String,
    pub from: String,
    pub text: String,
    #[serde(default)]
    pub replies: Vec<Reply>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<Cond>,
    /// Solar hour (0..24) it arrives at; with `when` too, both must hold.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_hour: Option<f64>,
    /// Deliver only once (default). Otherwise again each time `when` becomes true or the hour comes round.
    #[serde(default = "yes")]
    pub once: bool,
}

fn yes() -> bool {
    true
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Message {
    pub from: String,
    pub text: String,
    pub time: f64,
    pub read: bool,
    pub replies: Vec<Reply>,
    /// Index of the reply the player sent, once they did.
    pub replied: Option<usize>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct IncomingCall {
    pub from: String,
    pub lines: Vec<String>,
    pub then: Vec<Action>,
    pub time: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CallLogEntry {
    pub contact: String,
    /// incoming or outgoing
    pub direction: String,
    /// answered, declined or no_answer
    pub result: String,
    pub time: f64,
}

fn default_apps() -> Vec<String> {
    ["map", "contacts", "messages", "camera"].iter().map(|s| s.to_string()).collect()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Phone {
    pub contacts: BTreeMap<String, ContactDef>,
    /// Hidden contacts the player has unlocked (and any contact added by an action).
    pub unlocked: BTreeSet<String>,
    pub inbox: Vec<Message>,
    pub log: Vec<CallLogEntry>,
    /// Calls ringing now, oldest first.
    pub ringing: Vec<IncomingCall>,
    pub scheduled: BTreeMap<String, ScheduledDef>,
    pub delivered: BTreeSet<String>,
    /// Last value of each repeating scheduled message's condition (for rising edges).
    pub sched_last: BTreeMap<String, bool>,
    pub last_hour: Option<f64>,
    pub apps: Vec<String>,
    /// Actions waiting to run (reply and call outcomes).
    pub pending: Vec<Vec<Action>>,
    #[serde(skip)]
    sched_timer: f64,
}

impl Default for Phone {
    fn default() -> Self {
        Phone {
            contacts: BTreeMap::new(),
            unlocked: BTreeSet::new(),
            inbox: vec![],
            log: vec![],
            ringing: vec![],
            scheduled: BTreeMap::new(),
            delivered: BTreeSet::new(),
            sched_last: BTreeMap::new(),
            last_hour: None,
            apps: default_apps(),
            pending: vec![],
            sched_timer: 0.0,
        }
    }
}

fn id_list(v: &Value, what: &str) -> Result<Vec<Value>, String> {
    let list: Vec<Value> = match v {
        Value::Array(a) => a.clone(),
        Value::Object(m) => m
            .iter()
            .map(|(k, x)| {
                let mut x = x.clone();
                if let Some(o) = x.as_object_mut() {
                    o.entry("id").or_insert_with(|| json!(k));
                }
                x
            })
            .collect(),
        _ => return Err(format!("{what} must be a list of objects with an 'id' or an object keyed by id")),
    };
    for (i, x) in list.iter().enumerate() {
        if x.get("id").and_then(|i| i.as_str()).is_none() {
            return Err(format!("{what}[{i}] needs an 'id'"));
        }
    }
    Ok(list)
}

fn hour_crossed(last: f64, now: f64, h: f64) -> bool {
    let (l, n, h) = (last.rem_euclid(24.0), now.rem_euclid(24.0), h.rem_euclid(24.0));
    if l <= n { h > l && h <= n } else { h > l || h <= n }
}

impl Phone {
    /// Load contacts, or `{contacts, scheduled, apps}` (see the module doc).
    pub fn define(&mut self, v: &Value) -> Result<(), String> {
        let structured = v.as_object().is_some_and(|o| ["contacts", "scheduled", "apps"].iter().any(|k| o.get(*k).is_some_and(|x| x.is_array() || (*k != "apps" && x.is_object() && !x.get("name").is_some_and(|n| n.is_string())))));
        let (contacts, scheduled, apps) = if structured { (v.get("contacts"), v.get("scheduled"), v.get("apps")) } else { (Some(v), None, None) };
        if let Some(o) = v.as_object().filter(|_| structured) {
            for k in o.keys() {
                if !["contacts", "scheduled", "apps"].contains(&k.as_str()) {
                    return Err(format!("phone: unknown key '{k}' (use contacts, scheduled, apps)"));
                }
            }
        }
        let mut cs = vec![];
        if let Some(c) = contacts {
            for x in id_list(c, "contacts")? {
                let id = x["id"].as_str().unwrap_or("?").to_string();
                let mut d: ContactDef = serde_json::from_value(x).map_err(|e| format!("contact '{id}': {e}"))?;
                check_id("contact", &d.id)?;
                if d.name.is_empty() {
                    d.name = d.id.clone();
                }
                cs.push(d);
            }
        }
        let mut ss = vec![];
        if let Some(s) = scheduled {
            for x in id_list(s, "scheduled")? {
                let id = x["id"].as_str().unwrap_or("?").to_string();
                let d: ScheduledDef = serde_json::from_value(x).map_err(|e| format!("scheduled message '{id}': {e}"))?;
                check_id("scheduled message", &d.id)?;
                if d.when.is_none() && d.at_hour.is_none() {
                    return Err(format!("scheduled message '{id}': needs 'when' (a condition) or 'at_hour'"));
                }
                if d.at_hour.is_some_and(|h| !(0.0..24.0).contains(&h)) {
                    return Err(format!("scheduled message '{id}': at_hour must be 0 to 24"));
                }
                ss.push(d);
            }
        }
        let apps: Option<Vec<String>> = match apps {
            Some(a) => Some(serde_json::from_value(a.clone()).map_err(|_| "phone apps must be a list of strings".to_string())?),
            None => None,
        };
        for d in cs {
            self.contacts.insert(d.id.clone(), d);
        }
        for d in ss {
            self.scheduled.insert(d.id.clone(), d);
        }
        if let Some(a) = apps {
            self.apps = a;
        }
        Ok(())
    }

    pub fn name_of(&self, id: &str) -> String {
        self.contacts.get(id).map(|c| c.name.clone()).unwrap_or_else(|| id.to_string())
    }

    /// A text arrives.
    pub fn receive_text(&mut self, f: &str, t: &str, r: Vec<Reply>, now: f64, o: &mut Out) {
        if self.inbox.len() >= MAX_INBOX {
            let drop = self.inbox.iter().position(|m| m.read).unwrap_or(0);
            self.inbox.remove(drop);
        }
        let replies: Vec<String> = r.iter().map(|x| x.text.clone()).collect();
        self.inbox.push(Message { from: f.into(), text: t.into(), time: now, read: false, replies: r, replied: None });
        o.event("text_received", json!({"from": f, "name": self.name_of(f), "text": t, "index": self.inbox.len() - 1, "replies": replies}));
    }

    /// A call starts ringing.
    pub fn incoming_call(&mut self, f: &str, l: Vec<String>, then: Vec<Action>, now: f64, o: &mut Out) {
        if self.ringing.len() >= MAX_RINGING {
            let old = self.ringing.remove(0);
            self.push_log(&old.from, "incoming", "no_answer", now);
        }
        self.ringing.push(IncomingCall { from: f.into(), lines: l, then, time: now });
        o.event("call_incoming", json!({"from": f, "name": self.name_of(f)}));
    }

    pub fn unlock_contact(&mut self, c: &str, o: &mut Out) -> Result<(), String> {
        check_id("contact", c)?;
        if !self.contacts.is_empty() && !self.contacts.contains_key(c) {
            return Err(format!("no contact '{c}' (contacts: {})", self.contacts.keys().cloned().collect::<Vec<_>>().join(", ")));
        }
        if self.unlocked.insert(c.into()) {
            o.event("contact_unlocked", json!({"contact": c, "name": self.name_of(c)}));
        }
        Ok(())
    }

    /// In the contact list: defined and not hidden, or unlocked.
    pub fn has_contact(&self, c: &str) -> bool {
        self.unlocked.contains(c) || self.contacts.get(c).is_some_and(|d| !d.hidden)
    }

    fn push_log(&mut self, contact: &str, direction: &str, result: &str, time: f64) {
        if self.log.len() >= MAX_LOG {
            self.log.remove(0);
        }
        self.log.push(CallLogEntry { contact: contact.into(), direction: direction.into(), result: result.into(), time });
    }

    fn queue(&mut self, a: Vec<Action>) {
        if !a.is_empty() && self.pending.len() < MAX_PENDING {
            self.pending.push(a);
        }
    }

    fn ring_index(&self, from: Option<&str>) -> Result<usize, String> {
        if self.ringing.is_empty() {
            return Err("no call is ringing".into());
        }
        match from {
            None => Ok(0),
            Some(f) => self.ringing.iter().position(|c| c.from == f).ok_or_else(|| format!("no call from '{f}' is ringing")),
        }
    }

    /// Answer a ringing call (the oldest, or the one from `from`): plays its lines and queues `then`.
    pub fn answer(&mut self, from: Option<&str>, now: f64, o: &mut Out) -> Result<Value, String> {
        let i = self.ring_index(from)?;
        let call = self.ringing.remove(i);
        let name = self.name_of(&call.from);
        o.event("call_answered", json!({"from": call.from, "name": name, "direction": "incoming"}));
        for (k, l) in call.lines.iter().enumerate() {
            o.event("phone_line", json!({"from": call.from, "name": name, "index": k, "text": l}));
        }
        o.event("call_ended", json!({"from": call.from, "reason": "finished"}));
        self.push_log(&call.from, "incoming", "answered", now);
        self.queue(call.then);
        Ok(json!({"from": call.from, "lines": call.lines}))
    }

    pub fn decline(&mut self, from: Option<&str>, now: f64, o: &mut Out) -> Result<Value, String> {
        let i = self.ring_index(from)?;
        let call = self.ringing.remove(i);
        o.event("call_declined", json!({"from": call.from}));
        self.push_log(&call.from, "incoming", "declined", now);
        Ok(json!({"from": call.from}))
    }

    /// Send reply `reply` to message `message`: queues the reply's actions.
    pub fn reply(&mut self, message: usize, reply: usize, o: &mut Out) -> Result<Value, String> {
        let n = self.inbox.len();
        let m = self.inbox.get_mut(message).ok_or_else(|| format!("no message {message} (the inbox has {n})"))?;
        if m.replies.is_empty() {
            return Err(format!("message {message} from '{}' takes no reply", m.from));
        }
        if m.replied.is_some() {
            return Err(format!("message {message} was already answered"));
        }
        let r = m.replies.get(reply).cloned().ok_or_else(|| format!("message {message} has replies 0..{}", m.replies.len() - 1))?;
        m.replied = Some(reply);
        m.read = true;
        let from = m.from.clone();
        o.event("text_replied", json!({"from": from, "message": message, "reply": reply, "text": r.text}));
        self.queue(r.actions);
        Ok(json!({"from": from, "text": r.text}))
    }

    /// Call a contact: the first matching `call_actions` branch (conditions evaluated against `g`).
    pub fn call_contact(&mut self, c: &str, g: &Gameplay, view: &WorldView, now: f64, o: &mut Out) -> Result<Value, String> {
        if !self.has_contact(c) {
            let known: Vec<&String> = self.contacts.keys().filter(|k| self.has_contact(k)).collect();
            return Err(format!("'{c}' is not in the contact list (contacts: {})", known.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")));
        }
        let branch = self.contacts.get(c).and_then(|d| d.call_actions.iter().find(|b| b.cond.as_ref().is_none_or(|x| x.eval(g, view))).cloned());
        let name = self.name_of(c);
        let Some(b) = branch else {
            o.event("call_ended", json!({"contact": c, "reason": "no_answer"}));
            self.push_log(c, "outgoing", "no_answer", now);
            return Ok(json!({"contact": c, "answered": false}));
        };
        o.event("call_answered", json!({"from": c, "name": name, "direction": "outgoing"}));
        for (k, l) in b.lines.iter().enumerate() {
            o.event("phone_line", json!({"from": c, "name": name, "index": k, "text": l}));
        }
        o.event("call_ended", json!({"contact": c, "reason": "finished"}));
        self.push_log(c, "outgoing", "answered", now);
        self.queue(b.actions);
        Ok(json!({"contact": c, "answered": true, "lines": b.lines}))
    }

    /// Take over what actions did to the placeholder phone while this one was out.
    fn absorb(&mut self, other: Phone) {
        for m in other.inbox {
            if self.inbox.len() >= MAX_INBOX {
                self.inbox.remove(0);
            }
            self.inbox.push(m);
        }
        self.ringing.extend(other.ringing);
        self.ringing.truncate(MAX_RINGING);
        self.unlocked.extend(other.unlocked);
        self.log.extend(other.log);
        for p in other.pending {
            self.queue(p);
        }
    }

    /// Deliver scheduled messages whose time or condition has come, then run pending actions.
    /// The framework calls this with the phone taken out of `g`.
    pub fn tick(&mut self, dt: f64, v: &WorldView, g: &mut Gameplay, o: &mut Out) {
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        self.sched_timer -= dt;
        let hour_now = v.time_of_day;
        let last = self.last_hour.unwrap_or(hour_now);
        if self.sched_timer <= 0.0 && self.scheduled.keys().any(|k| !self.delivered.contains(k) || !self.scheduled[k].once) {
            self.sched_timer = 0.25;
            // conditions about contacts must see this phone, not the placeholder
            g.phone.unlocked = self.unlocked.clone();
            g.phone.contacts = self.contacts.clone();
            let mut due = vec![];
            for (id, s) in &self.scheduled {
                if s.once && self.delivered.contains(id) {
                    continue;
                }
                let cond = s.when.as_ref().is_none_or(|c| c.eval(g, v));
                let ok = match s.at_hour {
                    Some(h) => hour_crossed(last, hour_now, h) && cond,
                    None => {
                        let prev = self.sched_last.get(id).copied().unwrap_or(false);
                        cond && (s.once || !prev)
                    }
                };
                if s.at_hour.is_none() && !s.once {
                    due.push((id.clone(), None, Some(cond)));
                }
                if ok {
                    due.push((id.clone(), Some(s.clone()), None));
                }
            }
            for (id, s, edge) in due {
                if let Some(c) = edge {
                    self.sched_last.insert(id.clone(), c);
                }
                if let Some(s) = s {
                    self.delivered.insert(id);
                    self.receive_text(&s.from, &s.text, s.replies, g.time, o);
                }
            }
            g.phone = Phone::default();
            self.last_hour = Some(hour_now);
        } else if self.scheduled.values().any(|s| s.at_hour.is_some()) {
            // keep the hour window from the last check (do not move last_hour between checks)
        } else {
            self.last_hour = Some(hour_now);
        }
        for _ in 0..4 {
            if self.pending.is_empty() {
                break;
            }
            let pending = std::mem::take(&mut self.pending);
            for a in pending {
                g.run_actions(&a, v, o);
            }
            let side = std::mem::take(&mut g.phone);
            self.absorb(side);
        }
    }

    pub fn unread(&self) -> usize {
        self.inbox.iter().filter(|m| !m.read).count()
    }

    pub fn summary(&self) -> Value {
        json!({
            "unread": self.unread(),
            "ringing": self.ringing.first().map(|c| json!({"from": c.from, "name": self.name_of(&c.from)})),
            "contacts": self.contacts.keys().filter(|k| self.has_contact(k)).count(),
            "last_message": self.inbox.last().map(|m| json!({"from": m.from, "name": self.name_of(&m.from), "text": m.text, "read": m.read})),
            "apps": self.apps,
        })
    }

    fn state(&self) -> Value {
        let mut ids: Vec<&String> = self.contacts.keys().filter(|k| self.has_contact(k)).collect();
        for u in &self.unlocked {
            if !self.contacts.contains_key(u) {
                ids.push(u);
            }
        }
        json!({
            "contacts": ids.iter().map(|id| {
                let d = self.contacts.get(*id);
                json!({"id": id, "name": self.name_of(id), "number": d.map(|d| d.number.clone()).unwrap_or_default(), "portrait": d.map(|d| d.portrait.clone()).unwrap_or_default()})
            }).collect::<Vec<_>>(),
            "inbox": self.inbox.iter().enumerate().map(|(i, m)| json!({"index": i, "from": m.from, "name": self.name_of(&m.from), "text": m.text, "time": m.time, "read": m.read,
                "replies": m.replies.iter().map(|r| r.text.clone()).collect::<Vec<_>>(), "replied": m.replied})).collect::<Vec<_>>(),
            "unread": self.unread(),
            "ringing": self.ringing.iter().map(|c| json!({"from": c.from, "name": self.name_of(&c.from), "since": c.time})).collect::<Vec<_>>(),
            "log": self.log.iter().rev().take(20).collect::<Vec<_>>(),
            "apps": self.apps,
        })
    }
}

/// One frame of the phone with the whole game state: the same as what `Gameplay::tick` does
/// (take the phone out, tick it, put it back), for glue that wants one call.
pub fn phone_tick(g: &mut Gameplay, dt: f64, view: &WorldView, out: &mut Out) {
    let mut ph = std::mem::take(&mut g.phone);
    let pending = std::mem::take(&mut ph.pending);
    ph.tick(dt, view, g, out);
    let side = std::mem::replace(&mut g.phone, ph);
    g.phone.absorb(side);
    // the actions run with the real phone in place, so a condition about a contact sees it
    g.phone.pending.extend(pending);
    run_pending(g, view, out);
}

/// Run the phone's pending actions now (ops do this so replies take effect at once).
fn run_pending(g: &mut Gameplay, view: &WorldView, out: &mut Out) {
    for _ in 0..4 {
        let pending = std::mem::take(&mut g.phone.pending);
        if pending.is_empty() {
            return;
        }
        for a in pending {
            g.run_actions(&a, view, out);
        }
    }
}

pub fn ops() -> Vec<OpSpec> {
    vec![
        OpSpec { name: "phone_state", doc: "The phone as the player sees it: contacts, inbox (with indexes for phone_reply), ringing calls, the call log and apps.", params: &[], returns: "{contacts, inbox, unread, ringing, log, apps}" },
        OpSpec {
            name: "phone_reply",
            doc: "Send one of a text's replies; its actions run at once.",
            params: const { &[p("message", "int", true, "Inbox index of the message."), p("reply", "int", true, "Index of the reply.")] },
            returns: "{from, text}",
        },
        OpSpec { name: "phone_answer", doc: "Answer the ringing call (the oldest, or the one from a contact): its lines play as phone_line events, then its actions run.", params: const { &[p("from", "str", false, "Caller id.")] }, returns: "{from, lines}" },
        OpSpec { name: "phone_decline", doc: "Decline the ringing call (the oldest, or the one from a contact).", params: const { &[p("from", "str", false, "Caller id.")] }, returns: "{from}" },
        OpSpec { name: "phone_call", doc: "Call a contact in the list: the first of its call_actions whose condition holds plays (lines and actions), or nobody answers.", params: const { &[p("contact", "str", true, "Contact id.")] }, returns: "{contact, answered, lines?}" },
        OpSpec { name: "phone_read", doc: "Mark a message read, or every message when no index is given.", params: const { &[p("message", "int", false, "Inbox index.")] }, returns: "{unread}" },
    ]
}

fn index(p: &Value, k: &str) -> Result<usize, String> {
    p.get(k).and_then(|x| x.as_u64()).map(|x| x as usize).ok_or_else(|| format!("{k} must be a whole number of 0 or more"))
}

pub fn call(g: &mut Gameplay, op: &str, p: &Value, v: &WorldView, o: &mut Out) -> Result<Value, String> {
    let now = g.time;
    let r = match op {
        "phone_state" => return Ok(g.phone.state()),
        "phone_reply" => g.phone.reply(index(p, "message")?, index(p, "reply")?, o)?,
        "phone_answer" => g.phone.answer(p.get("from").and_then(|x| x.as_str()), now, o)?,
        "phone_decline" => g.phone.decline(p.get("from").and_then(|x| x.as_str()), now, o)?,
        "phone_call" => {
            let c = p.get("contact").and_then(|x| x.as_str()).ok_or("contact is required")?;
            let mut ph = std::mem::take(&mut g.phone);
            // conditions about the phone must see the real phone
            g.phone.unlocked = ph.unlocked.clone();
            g.phone.contacts = ph.contacts.clone();
            let r = ph.call_contact(c, g, v, now, o);
            g.phone = ph;
            r?
        }
        "phone_read" => {
            match p.get("message").filter(|x| !x.is_null()) {
                Some(_) => {
                    let i = index(p, "message")?;
                    let n = g.phone.inbox.len();
                    g.phone.inbox.get_mut(i).ok_or_else(|| format!("no message {i} (the inbox has {n})"))?.read = true;
                }
                None => g.phone.inbox.iter_mut().for_each(|m| m.read = true),
            }
            return Ok(json!({"unread": g.phone.unread()}));
        }
        _ => return Err(format!("no phone op '{op}'")),
    };
    run_pending(g, v, o);
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn defs() -> Value {
        json!({
            "contacts": [
                {"id": "ruth", "name": "Ruth", "number": "555-0142",
                 "call_actions": [{"if": {"flag": "met"}, "lines": ["Lay low."]},
                                  {"lines": ["Meet me."], "actions": [{"do": "set", "var": "met", "value": true}]}]},
                {"id": "fixer", "name": "The Fixer", "hidden": true}
            ],
            "scheduled": [
                {"id": "hello", "from": "ruth", "text": "Call me.", "when": {"flag": "arrived"},
                 "replies": [{"text": "OK", "actions": [{"do": "set", "var": "ok", "value": true}]}, {"text": "No"}]},
                {"id": "news", "from": "news", "text": "Morning!", "at_hour": 8, "once": false}
            ],
            "apps": ["map", "bank"]
        })
    }

    fn setup() -> Gameplay {
        let mut g = Gameplay::default();
        g.define(&json!({"contacts": defs()})).unwrap();
        g
    }

    #[test]
    fn parses_both_forms_and_errors() {
        let g = setup();
        assert_eq!(g.phone.contacts.len(), 2);
        assert_eq!(g.phone.apps, vec!["map", "bank"]);
        assert!(g.phone.has_contact("ruth") && !g.phone.has_contact("fixer"));
        let mut ph = Phone::default();
        ph.define(&json!({"bob": {"name": "Bob"}})).unwrap();
        assert!(ph.contacts.contains_key("bob"));
        ph.define(&json!([{"id": "al"}])).unwrap();
        assert_eq!(ph.contacts["al"].name, "al");
        let e = ph.define(&json!([{"id": "x", "nmae": "X"}])).unwrap_err();
        assert!(e.contains("contact 'x'") && e.contains("nmae"), "{e}");
        let e = ph.define(&json!({"scheduled": [{"id": "s", "from": "x", "text": "t"}]})).unwrap_err();
        assert!(e.contains("needs 'when'"), "{e}");
        assert!(ph.unlock_contact("nobody", &mut Out::default()).unwrap_err().contains("bob"));
    }

    #[test]
    fn scheduled_text_and_reply_runs_actions() {
        let mut g = setup();
        let v = WorldView::empty();
        let mut out = Out::default();
        g.tick(0.5, &v, &mut out);
        assert!(g.phone.inbox.is_empty());
        g.vars.insert("arrived".into(), json!(true));
        g.tick(0.5, &v, &mut out);
        assert_eq!(g.phone.inbox.len(), 1);
        assert!(out.events.iter().any(|e| e.kind == "text_received" && e.data["name"] == json!("Ruth")));
        g.tick(0.5, &v, &mut out);
        assert_eq!(g.phone.inbox.len(), 1); // once
        assert_eq!(g.phone.unread(), 1);
        let r = call(&mut g, "phone_reply", &json!({"message": 0, "reply": 0}), &v, &mut out).unwrap();
        assert_eq!(r["text"], json!("OK"));
        assert!(g.flag("ok"));
        assert!(call(&mut g, "phone_reply", &json!({"message": 0, "reply": 1}), &v, &mut out).unwrap_err().contains("already"));
        assert!(call(&mut g, "phone_reply", &json!({"message": 5, "reply": 0}), &v, &mut out).is_err());
    }

    #[test]
    fn at_hour_repeats_daily() {
        let mut g = setup();
        let mut out = Out::default();
        let mut v = WorldView::empty();
        for h in [6.0, 7.0, 7.9, 8.1, 9.0, 23.0, 2.0, 7.5, 8.5] {
            v.time_of_day = h;
            g.tick(0.3, &v, &mut out);
        }
        assert_eq!(g.phone.inbox.iter().filter(|m| m.from == "news").count(), 2);
    }

    #[test]
    fn incoming_call_answer_runs_then() {
        let mut g = setup();
        let v = WorldView::empty();
        let mut out = Out::default();
        let then: Vec<Action> = serde_json::from_value(json!([{"do": "contact", "contact": "fixer"}])).unwrap();
        g.run_actions(&[Action::Call { from: "fixer".into(), lines: vec!["I have work.".into(), "Interested?".into()], then }], &v, &mut out);
        assert_eq!(g.phone.ringing.len(), 1);
        assert!(out.events.iter().any(|e| e.kind == "call_incoming"));
        let r = call(&mut g, "phone_answer", &json!({}), &v, &mut out).unwrap();
        assert_eq!(r["lines"].as_array().unwrap().len(), 2);
        assert_eq!(out.events.iter().filter(|e| e.kind == "phone_line").count(), 2);
        assert!(g.phone.has_contact("fixer"));
        assert!(out.events.iter().any(|e| e.kind == "contact_unlocked"));
        assert!(call(&mut g, "phone_answer", &json!({}), &v, &mut out).unwrap_err().contains("no call"));
        g.phone.incoming_call("ruth", vec![], vec![], 0.0, &mut out);
        call(&mut g, "phone_decline", &json!({"from": "ruth"}), &v, &mut out).unwrap();
        assert_eq!(g.phone.log.last().unwrap().result, "declined");
    }

    #[test]
    fn calling_contacts_uses_first_matching_branch() {
        let mut g = setup();
        let v = WorldView::empty();
        let mut out = Out::default();
        let r = call(&mut g, "phone_call", &json!({"contact": "ruth"}), &v, &mut out).unwrap();
        assert_eq!(r["lines"], json!(["Meet me."]));
        assert!(g.flag("met"));
        let r = call(&mut g, "phone_call", &json!({"contact": "ruth"}), &v, &mut out).unwrap();
        assert_eq!(r["lines"], json!(["Lay low."]));
        assert!(call(&mut g, "phone_call", &json!({"contact": "fixer"}), &v, &mut out).unwrap_err().contains("not in the contact list"));
        g.phone.unlock_contact("fixer", &mut out).unwrap();
        let r = call(&mut g, "phone_call", &json!({"contact": "fixer"}), &v, &mut out).unwrap();
        assert_eq!(r["answered"], json!(false));
    }

    #[test]
    fn actions_during_tick_reach_the_real_phone_and_save_round_trip() {
        let mut g = setup();
        let v = WorldView::empty();
        let mut out = Out::default();
        let acts: Vec<Action> = serde_json::from_value(json!([{"do": "text", "from": "ruth", "text": "Again"}, {"do": "contact", "contact": "fixer"}])).unwrap();
        g.phone.pending.push(acts);
        g.tick(0.1, &v, &mut out);
        assert_eq!(g.phone.inbox.len(), 1);
        assert!(g.phone.has_contact("fixer"));
        call(&mut g, "phone_read", &json!({}), &v, &mut out).unwrap();
        assert_eq!(g.phone.unread(), 0);
        let s = serde_json::to_value(&g.phone).unwrap();
        let back: Phone = serde_json::from_value(s).unwrap();
        assert_eq!(back.contacts, g.phone.contacts);
        assert_eq!(back.inbox, g.phone.inbox);
        assert_eq!(back.scheduled, g.phone.scheduled);
        let st = call(&mut g, "phone_state", &json!({}), &v, &mut out).unwrap();
        assert_eq!(st["contacts"].as_array().unwrap().len(), 2);
        assert!(call(&mut g, "phone_nope", &json!({}), &v, &mut out).is_err());
    }
}
