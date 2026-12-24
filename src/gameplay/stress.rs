//! Tests that play rough: one for each bug a player or a maker could run into, and random play that
//! throws valid and nonsense input at every operation and at missions, checking after each step that
//! the state is still sane.

use super::mission::{Mission, NodeDef};
use super::*;

fn at(x: f64) -> WorldView<'static> {
    WorldView { player_pos: [x, 0.0, 0.0], ..WorldView::empty() }
}

fn game(defs: Value) -> Gameplay {
    let mut g = Gameplay::default();
    g.define(&defs).unwrap_or_else(|e| panic!("{e}"));
    g
}

fn start(g: &mut Gameplay, id: &str, v: &WorldView) -> Out {
    let mut out = Out::default();
    g.with_missions(|ms, g| ms.start(id, g, v, &mut out, 0)).unwrap();
    g.carry(&out);
    out
}

fn retry(g: &mut Gameplay, id: &str, v: &WorldView) -> Out {
    let mut out = Out::default();
    g.with_missions(|ms, g| ms.retry(id, g, v, &mut out)).unwrap();
    g.flush_mission_ops(v, &mut out);
    g.carry(&out);
    out
}

fn step(g: &mut Gameplay, dt: f64, v: &WorldView) -> Out {
    let mut out = Out::default();
    g.tick(dt, v, &mut out);
    out
}

fn has(o: &Out, kind: &str) -> bool {
    o.events.iter().any(|e| e.kind == kind)
}

/// Save and load, the way a save game does.
fn reload(g: &Gameplay) -> Gameplay {
    serde_json::from_str(&serde_json::to_string(g).unwrap()).unwrap()
}

#[test]
fn goals_added_while_the_objective_runs() {
    let one = json!({"id": "m", "nodes": [
        {"id": "o", "type": "objective", "text": "Go", "goals": [{"reach": [50, 0, 0]}], "next": "e"}, {"id": "e", "type": "end"}]});
    let mut two = one.clone();
    two["nodes"][0]["goals"] = json!([{"reach": [50, 0, 0]}, {"event": "bell"}, {"reach": [60, 0, 0]}]);
    let mut g = game(json!({"missions": [one]}));
    start(&mut g, "m", &at(0.0));
    g.define(&json!({"missions": [two]})).unwrap();
    step(&mut g, 0.1, &at(55.0));
    assert!(g.missions.active["m"].met.len() == 3);
    let mut out = Out::default();
    g.run_actions(&[Action::Emit { event: "bell".into(), data: json!({}) }], &at(0.0), &mut out);
    g.carry(&out);
    step(&mut g, 0.1, &at(0.0));
    assert!(g.missions.completed.contains_key("m"));
}

#[test]
fn an_event_raised_between_frames_reaches_the_mission_once() {
    let m = json!({"id": "m", "nodes": [
        {"id": "a", "type": "objective", "text": "1", "goals": [{"event": "bell"}], "next": "b"},
        {"id": "b", "type": "objective", "text": "2", "goals": [{"event": "bell"}], "next": "e"}, {"id": "e", "type": "end"}]});
    let mut g = game(json!({"missions": [m]}));
    let ring = |g: &mut Gameplay| {
        let mut out = Out::default();
        g.run_actions(&[Action::Emit { event: "bell".into(), data: json!({}) }], &at(0.0), &mut out);
        g.carry(&out);
    };
    ring(&mut g); // before the mission: must not count
    start(&mut g, "m", &at(0.0));
    step(&mut g, 0.1, &at(0.0));
    assert_eq!(g.missions.active["m"].node, "a");
    ring(&mut g);
    step(&mut g, 0.1, &at(0.0));
    assert_eq!(g.missions.active["m"].node, "b", "one bell, one objective");
    step(&mut g, 0.1, &at(0.0));
    assert_eq!(g.missions.active["m"].node, "b", "the same bell does not count twice");
    ring(&mut g);
    step(&mut g, 0.1, &at(0.0));
    assert!(g.missions.completed.contains_key("m"));
}

#[test]
fn a_mission_sees_another_one_finish() {
    let a = json!({"id": "a", "nodes": [{"id": "w", "type": "wait", "seconds": 1, "next": "e"}, {"id": "e", "type": "end"}]});
    // 'b' and 'z' run before and after 'a' in the list: the order must not matter
    let watch = |id: &str| json!({"id": id, "nodes": [{"id": "o", "type": "objective", "text": "Wait for a", "goals": [{"event": "mission_completed", "where": {"id": "a"}}], "next": "e"}, {"id": "e", "type": "end"}]});
    let mut g = game(json!({"missions": [watch("0"), a, watch("z")]}));
    for id in ["0", "a", "z"] {
        start(&mut g, id, &at(0.0));
    }
    step(&mut g, 1.1, &at(0.0));
    step(&mut g, 0.1, &at(0.0));
    assert!(g.missions.completed.contains_key("0") && g.missions.completed.contains_key("z"), "{:?}", g.missions.active);
}

#[test]
fn bonus_goals_set_their_variable() {
    let m = json!({"id": "m", "nodes": [
        {"id": "o", "type": "objective", "text": "Go", "goals": [{"reach": [50, 0, 0]}, {"reach": [0, 0, 0], "optional": true, "bonus_var": "neat"}], "next": "e"},
        {"id": "e", "type": "end"}]});
    let mut g = game(json!({"missions": [m]}));
    start(&mut g, "m", &at(0.0));
    assert!(g.flag("neat"));
}

fn two_jobs() -> Gameplay {
    game(json!({"money": 100, "items": [{"id": "key"}], "missions": [
        {"id": "long", "on_start": [{"do": "money", "amount": 10}], "time_limit": 100, "nodes": [
            {"id": "o", "type": "objective", "text": "Far away", "goals": [{"reach": [500, 0, 0]}], "next": "cp"},
            {"id": "cp", "type": "checkpoint", "next": "p"},
            {"id": "p", "type": "objective", "text": "Farther", "goals": [{"reach": [900, 0, 0]}], "fail_if": [{"if": {"flag": "seen"}, "reason": "Seen"}], "next": "e"},
            {"id": "e", "type": "end", "actions": [{"do": "money", "amount": 1000}, {"do": "xp", "amount": 50}, {"do": "give_item", "item": "key"}]}]},
        {"id": "short", "nodes": [{"id": "w", "type": "wait", "seconds": 1, "next": "e"},
            {"id": "e", "type": "end", "actions": [{"do": "money", "amount": 7}, {"do": "give_item", "item": "key"}]}]},
        {"id": "after", "requires": {"all": [{"mission": "short"}, {"item": "key"}]}, "nodes": [{"id": "e", "type": "end"}]}
    ]}))
}

#[test]
fn retry_keeps_what_other_missions_gave() {
    let mut g = two_jobs();
    start(&mut g, "long", &at(0.0));
    assert_eq!(g.economy.money, 110);
    start(&mut g, "short", &at(0.0));
    step(&mut g, 2.0, &at(0.0));
    assert_eq!((g.economy.money, g.inventory.count("key")), (117, 1));
    // fail the long one, save and load in between, and try again from the start
    step(&mut g, 200.0, &at(0.0));
    assert!(g.missions.failed.contains_key("long"));
    let mut g = {
        let mut back = reload(&g);
        std::mem::swap(&mut back.missions.defs, &mut g.missions.defs);
        back
    };
    retry(&mut g, "long", &at(0.0));
    assert_eq!((g.economy.money, g.inventory.count("key")), (117, 1), "the money for starting is not paid twice, the other reward stays");
    assert_eq!(g.missions.state_of("after", &g, &at(0.0)), "available");
    // done with every checkpoint: nothing is remembered any more
    let mut out = Out::default();
    g.missions.stop("long", &mut out);
    assert!(g.missions.done.is_empty());
}

#[test]
fn retry_goes_back_to_the_place_and_the_clock_of_the_checkpoint() {
    let mut g = two_jobs();
    start(&mut g, "long", &at(0.0));
    step(&mut g, 40.0, &at(500.0));
    assert_eq!(g.missions.active["long"].node, "p");
    step(&mut g, 20.0, &at(500.0));
    g.vars.insert("seen".into(), json!(true));
    let o = step(&mut g, 1.0, &at(899.0)); // failing right at the goal
    let e = o.events.iter().find(|e| e.kind == "mission_failed").unwrap();
    assert_eq!((e.data["can_retry"].clone(), e.data["checkpoint"].clone()), (json!(true), json!("cp")));
    let o = retry(&mut g, "long", &at(899.0));
    assert!(o.effects.iter().any(|e| matches!(e, Effect::Teleport { position } if position[0] == 500.0)));
    let run = &g.missions.active["long"];
    assert_eq!((run.node.as_str(), run.elapsed, run.attempts), ("p", 40.0, 1));
    assert!(!g.flag("seen"));
    let v = g.missions.hud(&g, &at(500.0)).unwrap();
    assert_eq!(v["time_left"], json!(60.0));
    assert_eq!(v["marker"], json!([900.0, 0.0, 0.0]));
    assert_eq!(v["goals"][0]["kind"], json!("reach"));
    let o = step(&mut g, 1.0, &at(900.0));
    let e = o.events.iter().find(|e| e.kind == "mission_completed").unwrap();
    assert_eq!(e.data["rewards"], json!({"money": 1000, "xp": 50, "items": {"key": 1}}));
}

#[test]
fn retry_can_start_other_missions_from_actions() {
    let mut g = game(json!({"missions": [
        {"id": "a", "nodes": [{"id": "s", "type": "action", "actions": [{"do": "start_mission", "mission": "b"}], "next": "f"}, {"id": "f", "type": "branch", "cases": [{"if": {"flag": "ok"}, "next": "e"}], "else": "x"}, {"id": "x", "type": "fail"}, {"id": "e", "type": "end"}]},
        {"id": "b", "repeatable": true, "nodes": [{"id": "e", "type": "end"}]}]}));
    start(&mut g, "a", &at(0.0));
    g.flush_mission_ops(&at(0.0), &mut Out::default());
    assert!(g.missions.failed.contains_key("a"));
    retry(&mut g, "a", &at(0.0));
    assert_eq!(g.missions.completed["b"].times, 2);
}

#[test]
fn a_failed_marker_mission_can_be_taken_again() {
    let mut g = game(json!({"missions": [{"id": "m", "retry": "none", "start_when": {"near": [0, 0, 0], "radius": 5}, "nodes": [
        {"id": "w", "type": "wait", "seconds": 1, "next": "f"}, {"id": "f", "type": "branch", "cases": [{"if": {"flag": "ok"}, "next": "e"}], "else": "x"},
        {"id": "x", "type": "fail"}, {"id": "e", "type": "end"}]}]}));
    step(&mut g, 0.1, &at(0.0));
    step(&mut g, 2.0, &at(0.0));
    assert!(g.missions.failed.contains_key("m"));
    step(&mut g, 1.0, &at(0.0));
    assert!(g.missions.active.is_empty(), "still on the marker: it does not start again and again");
    step(&mut g, 1.0, &at(50.0));
    step(&mut g, 1.0, &at(0.0));
    assert!(g.missions.active.contains_key("m"));
}

#[test]
fn goals_about_how_things_stand_must_still_hold() {
    let mut g = game(json!({"items": [{"id": "bag"}], "missions": [{"id": "m", "nodes": [
        {"id": "o", "type": "objective", "text": "Bring the bag, unfollowed", "goals": [{"item": "bag"}, {"when": {"wanted": 0}}, {"reach": [100, 0, 0]}], "next": "e"}, {"id": "e", "type": "end"}]}]}));
    start(&mut g, "m", &at(0.0));
    let mut out = Out::default();
    g.inventory.add("bag", 1, &mut out).unwrap();
    step(&mut g, 0.1, &at(0.0));
    assert_eq!(g.missions.active["m"].met, [true, true, false]);
    g.inventory.remove("bag", 1, &mut out).unwrap();
    g.law.set_wanted(2, &at(0.0), &mut out);
    let o = step(&mut g, 0.1, &at(100.0));
    assert!(has(&o, "goal_lost") && g.missions.active.contains_key("m"));
    assert_eq!(g.missions.active["m"].met, [false, false, true]);
    g.inventory.add("bag", 1, &mut out).unwrap();
    g.law.set_wanted(0, &at(0.0), &mut out);
    step(&mut g, 0.1, &at(100.0));
    assert!(g.missions.completed.contains_key("m"));
}

#[test]
fn a_dialogue_with_nothing_to_choose_goes_on_or_says_so_once() {
    let d = |next: Value| json!({"id": "m", "nodes": [{"id": "d", "type": "dialogue", "choices": [{"text": "Pay", "if": {"money": 100}, "next": "e"}], "next": next}, {"id": "e", "type": "end"}]});
    let mut g = game(json!({"missions": [d(json!(null))]}));
    let mut warnings = 0;
    start(&mut g, "m", &at(0.0)).events.iter().for_each(|e| warnings += (e.kind == "mission_warning") as u32);
    for _ in 0..5 {
        step(&mut g, 0.1, &at(0.0)).events.iter().for_each(|e| warnings += (e.kind == "mission_warning") as u32);
    }
    assert_eq!(warnings, 1);
    g.economy.money = 100;
    step(&mut g, 0.1, &at(0.0));
    assert_eq!(g.missions.hud(&g, &at(0.0)).unwrap()["choices"][0]["text"], json!("Pay"));
    let mut g = game(json!({"missions": [d(json!("e"))]}));
    start(&mut g, "m", &at(0.0));
    assert!(g.missions.completed.contains_key("m"));
}

#[test]
fn an_endless_loop_neither_hangs_nor_floods() {
    let mut g = game(json!({"missions": [{"id": "m", "nodes": [
        {"id": "a", "type": "action", "actions": [], "next": "b"}, {"id": "b", "type": "branch", "cases": [{"if": {"flag": "out"}, "next": "e"}], "else": "a"}, {"id": "e", "type": "end"}]}]}));
    let mut warnings = start(&mut g, "m", &at(0.0)).events.iter().filter(|e| e.kind == "mission_warning").count();
    for _ in 0..200 {
        warnings += step(&mut g, 0.1, &at(0.0)).events.iter().filter(|e| e.kind == "mission_warning").count();
    }
    assert!(warnings <= 2, "{warnings}");
    assert!(g.missions.active["m"].path.len() <= 2000);
    g.vars.insert("out".into(), json!(true));
    step(&mut g, 0.1, &at(0.0));
    assert!(g.missions.completed.contains_key("m"));
}

#[test]
fn done_stays_done_while_a_repeatable_mission_runs_again() {
    let mut g = game(json!({"missions": [
        {"id": "a", "repeatable": true, "nodes": [{"id": "w", "type": "wait", "seconds": 1, "next": "e"}, {"id": "e", "type": "end", "outcome": "ok"}]},
        {"id": "b", "requires": {"mission": "a"}, "nodes": [{"id": "e", "type": "end"}]}]}));
    start(&mut g, "a", &at(0.0));
    step(&mut g, 2.0, &at(0.0));
    assert_eq!(g.missions.state_of("b", &g, &at(0.0)), "available");
    start(&mut g, "a", &at(0.0));
    assert_eq!(g.missions.state_of("b", &g, &at(0.0)), "available", "playing it again does not lock what it opened");
}

#[test]
fn random_nodes_are_random_and_never_take_weight_zero() {
    let m = json!({"id": "m", "repeatable": true, "nodes": [{"id": "r", "type": "random", "options": [{"next": "a"}, {"next": "b"}, {"weight": 0, "next": "never"}]},
        {"id": "a", "type": "end", "outcome": "a"}, {"id": "b", "type": "end", "outcome": "b"}, {"id": "never", "type": "end", "outcome": "never"}]});
    let mut count = BTreeMap::new();
    for t in 0..200 {
        let mut g = game(json!({"missions": [m.clone()]}));
        g.time = t as f64 * 0.37;
        start(&mut g, "m", &at(0.0));
        *count.entry(g.missions.outcome("m").unwrap().to_string()).or_insert(0) += 1;
    }
    assert!(count["a"] > 60 && count["b"] > 60 && !count.contains_key("never"), "{count:?}");
}

#[test]
fn rewards_wait_for_room_in_the_bag() {
    let mut g = game(json!({"items": [{"id": "brick", "max_stack": 1}, {"id": "prize"}], "inventory": {"max_slots": 1}}));
    let mut out = Out::default();
    g.inventory.add("brick", 1, &mut out).unwrap();
    g.run_actions(&[Action::GiveItem { item: "prize".into(), count: 2 }], &at(0.0), &mut out);
    assert!(has(&out, "item_waiting") && g.inventory.count("prize") == 0);
    step(&mut g, 0.1, &at(0.0));
    assert_eq!(g.inventory.count("prize"), 0);
    g.inventory.remove("brick", 1, &mut out).unwrap();
    step(&mut g, 0.1, &at(0.0));
    assert_eq!(g.inventory.count("prize"), 2);
}

#[test]
fn loading_the_definitions_again_leaves_the_player_alone() {
    let defs = json!({"money": 50, "combat": {"player": {"max_armor": 100, "armor": 60}}, "items": [{"id": "x"}]});
    let mut g = game(defs.clone());
    let mut out = Out::default();
    g.economy.add_money(500, "", &mut out).unwrap();
    g.combat.player.armor = 10.0;
    let mut g = reload(&g);
    g.define(&defs).unwrap();
    assert_eq!((g.economy.money, g.combat.player.armor), (550, 10.0));
    g.define(&json!({"money": 80})).unwrap();
    assert_eq!(g.economy.money, 80, "a changed starting amount is applied");
}

#[test]
fn deliveries_cannot_be_farmed() {
    let mut g = game(json!({"items": [{"id": "parcel"}], "activities": [{"id": "run", "kind": "delivery", "item": "parcel", "dropoff": [500, 0, 0]}]}));
    for _ in 0..3 {
        let mut out = Out::default();
        g.call_op("activity_start", &json!({"id": "run"}), &at(0.0), &mut out).unwrap();
        g.carry(&out);
        step(&mut g, 0.1, &at(0.0));
        assert_eq!(g.inventory.count("parcel"), 1);
        g.call_op("activity_abort", &json!({}), &at(0.0), &mut Out::default()).unwrap();
        step(&mut g, 0.1, &at(0.0));
        assert_eq!(g.inventory.count("parcel"), 0);
    }
}

#[test]
fn bodies_do_not_chase_and_small_crimes_stay_small() {
    let mut g = Gameplay::default();
    let cop = [ActorView { id: 7, pos: [2.0, 0.0, 0.0], tags: vec!["police".into()], ..Default::default() }];
    let v = WorldView { actors: &cop, ..WorldView::empty() };
    step(&mut g, 0.1, &v);
    let mut out = Out::default();
    for _ in 0..200 {
        g.commit_crime("vandalism", [0.0; 3], true, &v, &mut out).unwrap();
    }
    assert_eq!(g.law.wanted, 1);
    g.law.clock += 100.0;
    g.commit_crime("theft", [0.0; 3], true, &v, &mut out).unwrap();
    assert!(g.law.wanted <= 2);
    g.call_op("combat_damage", &json!({"target": 7, "amount": 1000, "by": "player"}), &v, &mut out).unwrap();
    assert_eq!(out.events.iter().filter(|e| e.data["crime"] == json!("assault") && e.kind == "actor_damaged").count(), 0, "a kill is one crime");
    g.law.busted_time = 0.0;
    for _ in 0..20 {
        assert!(!has(&step(&mut g, 0.5, &v), "busted"), "a dead officer arrested the player");
    }
}

// random play

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() >> 11) as usize % n.max(1)
    }
    fn chance(&mut self, p: f64) -> bool {
        ((self.next() >> 11) as f64 / (1u64 << 53) as f64) < p
    }
    fn pick<'a, T>(&mut self, v: &'a [T]) -> &'a T {
        &v[self.below(v.len())]
    }
}

/// Everything that must hold whatever a player, a script or an agent does.
fn check(g: &Gameplay, what: &str) {
    assert!(g.economy.money >= -g.economy.config.max_debt, "{what}: money {}", g.economy.money);
    assert!(g.inventory.items.values().all(|n| *n > 0), "{what}: an empty stack is kept: {:?}", g.inventory.items);
    let v = serde_json::to_value(g).unwrap();
    // no infinity or NaN: JSON writes those as null, and a number that was null cannot be loaded
    let text = serde_json::to_string(&v).unwrap();
    let back: Gameplay = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{what}: the save does not load: {e}"));
    let again = serde_json::to_value(&back).unwrap();
    if !same(&again, &v) {
        panic!("{what}: a save changes when loaded: {}", first_difference("", &v, &again));
    }
    let p = &g.combat.player;
    assert!(p.health >= 0.0 && p.health <= p.max_health && p.armor >= 0.0, "{what}: health {} armour {}", p.health, p.armor);
    assert!(g.law.wanted <= law::MAX_WANTED && g.law.heat >= 0.0, "{what}: law");
    for (id, r) in &g.missions.active {
        assert!(g.missions.defs.contains_key(id), "{what}: '{id}' runs without a definition");
        assert!(g.missions.defs[id].nodes.contains_key(&r.node), "{what}: '{id}' is at a missing node");
        assert!(!g.missions.failed.contains_key(id), "{what}: '{id}' both runs and failed");
    }
    if let Some(f) = &g.missions.focus {
        assert!(g.missions.active.contains_key(f), "{what}: the HUD follows '{f}', which does not run");
    }
}

/// Equal but for the last digits of a number (reading a float from JSON may round them).
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w))),
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(v, w)| same(v, w)),
        (Value::Number(x), Value::Number(y)) => x == y || x.as_f64().zip(y.as_f64()).is_some_and(|(x, y)| (x - y).abs() <= 1e-12 * x.abs().max(1.0)),
        _ => a == b,
    }
}

fn first_difference(path: &str, a: &Value, b: &Value) -> String {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            for k in x.keys().chain(y.keys()) {
                let (p, q) = (x.get(k).unwrap_or(&Value::Null), y.get(k).unwrap_or(&Value::Null));
                if !same(p, q) {
                    return first_difference(&format!("{path}/{k}"), p, q);
                }
            }
            path.to_string()
        }
        _ => format!("{path}: {a} became {b}"),
    }
}

fn world() -> Value {
    json!({
        "money": 500,
        "items": [{"id": "key", "tags": ["quest"]}, {"id": "bread", "value": 5, "max_stack": 3, "weight": 0.5}, {"id": "gold", "value": 1000, "illegal": true}, {"id": "vest", "value": 100, "max_stack": 1, "slot": "body"}],
        "inventory": {"max_slots": 6, "max_weight": 40},
        "shops": [{"id": "corner", "stock": [{"item": "bread"}, {"item": "vest", "count": 2}, {"item": "gold"}]}],
        "factions": [{"id": "police"}, {"id": "reds", "relations": {"blues": -80}}, {"id": "blues", "relations": {"reds": -80}}],
        "properties": [{"id": "flat", "price": 200, "income_per_day": 50, "capacity": 2, "storage": "store", "upgrades": [{"id": "alarm", "price": 20}]}],
        "weapons": [{"id": "bat", "kind": "melee", "damage": 20, "range": 3}, {"id": "pistol", "kind": "pistol", "damage": 25, "range": 50, "clip": 8}, {"id": "grenade", "kind": "thrown", "damage": 90, "range": 30, "blast_radius": 6}],
        "progression": {"perks": [{"id": "tough", "cost": 1, "actions": [{"do": "health", "amount": 10}]}]},
        "contacts": [{"id": "ruth", "name": "Ruth"}],
        "interactions": [{"id": "door", "position": [1, 0, 1], "actions": [{"do": "add", "var": "opened", "amount": 1}]}],
        "activities": [
            {"id": "run", "kind": "delivery", "item": "key", "dropoff": [30, 0, 0], "time_limit": 60, "on_complete": [{"do": "money", "amount": 50}]},
            {"id": "race", "kind": "race", "checkpoints": [[10, 0, 0], [20, 0, 0]], "checkpoint_radius": 6}],
        "missions": [
            {"id": "m1", "repeatable": true, "time_limit": 90, "on_start": [{"do": "give_item", "item": "key"}], "on_fail": [{"do": "take_item", "item": "key"}], "nodes": [
                {"id": "go", "type": "objective", "text": "Go", "goals": [{"reach": [30, 0, 0]}, {"item": "bread", "count": 2, "optional": true, "bonus_var": "fed"}], "next": "cp"},
                {"id": "cp", "type": "checkpoint", "save": true, "next": "talk"},
                {"id": "talk", "type": "dialogue", "lines": [{"text": "Well?"}], "choices": [{"text": "Fight", "next": "kill", "actions": [{"do": "wanted", "add": 1}]}, {"text": "Pay", "if": {"money": 100}, "next": "pay"}], "choice_seconds": 4},
                {"id": "kill", "type": "objective", "text": "Fight", "goals": [{"kill": "enemy", "count": 2}, {"when": {"wanted": 0}}], "time_limit": 30, "on_timeout": "luck", "next": "won"},
                {"id": "pay", "type": "action", "actions": [{"do": "money", "amount": -100}, {"do": "start_mission", "mission": "m2"}], "next": "luck"},
                {"id": "luck", "type": "random", "options": [{"next": "won"}, {"next": "lost"}, {"next": "go"}]},
                {"id": "lost", "type": "fail", "reason": "Bad luck"},
                {"id": "won", "type": "end", "outcome": "won", "actions": [{"do": "money", "amount": 200}, {"do": "xp", "amount": 100}, {"do": "unlock_mission", "mission": "m3"}]}]},
            {"id": "m2", "repeatable": true, "start_when": {"near": [0, 0, 0], "radius": 3}, "nodes": [
                {"id": "film", "type": "cinematic", "name": "x", "seconds": 2, "next": "s"},
                {"id": "s", "type": "objective", "text": "Hold", "goals": [{"survive": 3}], "fail_if": [{"if": {"near": [30, 0, 0], "radius": 5}}], "actions": [{"do": "start_activity", "activity": "run"}], "next": "b"},
                {"id": "b", "type": "branch", "cases": [{"if": {"flag": "fed"}, "next": "e"}], "else": "w"},
                {"id": "w", "type": "wait", "seconds": 1, "next": "e"}, {"id": "e", "type": "end", "actions": [{"do": "give_item", "item": "bread", "count": 2}]}]},
            {"id": "m3", "locked": true, "requires": {"mission": "m1"}, "retry": "start", "nodes": [
                {"id": "u", "type": "objective", "text": "Use", "mode": "any", "goals": [{"interact": "door", "next": "e"}, {"event": "bell", "next": "f"}]}, {"id": "f", "type": "fail"}, {"id": "e", "type": "end"}]}
        ]
    })
}

/// A value for an operation's parameter: mostly the right type, sometimes anything at all.
fn value(r: &mut Rng, name: &str, ty: &str) -> Value {
    if r.chance(0.08) {
        return r.pick(&[json!(null), json!(-1), json!(1e308), json!(-1e308), json!(""), json!([]), json!({}), json!(true), json!(i64::MIN), json!(u64::MAX), json!([1, "x", null]), json!("\u{0}\u{202e}")]).clone();
    }
    // most of the time something the game knows by that name
    if r.chance(0.7) {
        let known: &[&str] = match name {
            "item" => &["key", "bread", "gold", "vest"],
            "shop" => &["corner"],
            "property" => &["flat"],
            "upgrade" => &["alarm"],
            "container" => &["stash"],
            "weapon" => &["bat", "pistol", "grenade"],
            "slot" => &["body"],
            "perk" => &["tough"],
            "crime" => &["theft", "murder"],
            "faction" | "a" | "b" => &["police", "reds", "blues"],
            "contact" | "from" => &["ruth"],
            "vehicle" => &["van"],
            _ => &[],
        };
        if !known.is_empty() {
            return json!(r.pick(known));
        }
        match name {
            "count" | "amount" | "points" | "ammo" | "message" | "reply" | "target" | "actor" | "level" => return json!(r.below(5)),
            "items" | "crimes" | "factions" | "interactions" => return json!([{"id": format!("new{}", r.below(3)), "position": [0, 0, 0]}]),
            "interaction" => return json!({"id": "bell", "position": [0, 0, 0]}),
            _ => {}
        }
    }
    const IDS: &[&str] = &["key", "bread", "gold", "vest", "corner", "police", "reds", "blues", "flat", "ruth", "door", "run", "race", "m1", "m2", "m3", "theft", "murder", "pistol", "player", "stash", "respect", "driving", "nobody"];
    const NUMS: &[f64] = &[0.0, 1.0, 2.0, 3.0, 5.0, 10.0, 100.0, 1000.0, -1.0, -50.0, 0.5, 1e9, 4.294967295e9, 9.007199254740991e15, 1e18];
    match ty {
        "int" => {
            let x = *r.pick(NUMS);
            if name == "seconds" { json!((x as i64).clamp(0, 1000)) } else { json!(x as i64) }
        }
        "num" => json!(*r.pick(NUMS)),
        "bool" => json!(r.chance(0.5)),
        "vec3" => json!([*r.pick(NUMS), 0, *r.pick(NUMS)]),
        "arr" => json!([value(r, name, "str"), value(r, name, "num")]),
        "obj" => json!({"id": r.pick(IDS), "count": r.pick(NUMS)}),
        "any" if r.chance(0.5) => json!(*r.pick(NUMS)),
        _ => json!(r.pick(IDS)),
    }
}

/// Games played at random. AUTBOT_STRESS=1000 looks harder.
fn seeds() -> u64 {
    std::env::var("AUTBOT_STRESS").ok().and_then(|s| s.parse().ok()).unwrap_or(12)
}

fn hammer(seed: u64, steps: usize, worked: &mut std::collections::BTreeSet<&'static str>) {
    let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let defs = world();
    let mut g = game(defs.clone());
    let ops = all_ops();
    let mut time = 0.0;
    let mut pos = [0.0; 3];
    let actors: Vec<ActorView> = (1..6u32).map(|i| ActorView { id: i, pos: [i as f64 * 4.0, 0.0, 0.0], tags: vec![["enemy", "police", "civilian", "enemy", "guard"][i as usize - 1].into()], ..Default::default() }).collect();
    for n in 0..steps {
        let here = &actors[..r.below(actors.len() + 1)];
        let events = if r.chance(0.2) { vec![GameEvent::new(r.pick(&["bell", "actor_killed", "interacted", "entity_hit", "cinematic_finished"]), json!({"id": r.below(6), "tags": ["enemy"], "impulse": 5, "name": "x"}))] } else { vec![] };
        if r.chance(0.2) {
            pos = [*r.pick(&[0.0, 1.0, 10.0, 20.0, 30.0, 500.0]), 0.0, *r.pick(&[0.0, 1.0, 5.0])];
        }
        let held = ["interact".to_string()];
        let v = WorldView { time, time_of_day: (time / 60.0) % 24.0, day: (time / 1440.0).floor(), player_pos: pos, player_speed: r.below(8) as f64, actors: here, engine_events: &events, actions: if r.chance(0.2) { &held } else { &[] }, ..WorldView::empty() };
        let mut out = Out::default();
        let mut what;
        match r.below(12) {
            0..=4 => {
                let (_, op) = r.pick(&ops);
                let mut p = serde_json::Map::new();
                for q in op.params {
                    if (q.required && r.chance(0.97)) || r.chance(0.3) {
                        p.insert(q.name.into(), value(&mut r, q.name, q.ty));
                    }
                }
                let p = Value::Object(p);
                what = format!("seed {seed} step {n}: {} {p}", op.name);
                let before = g.economy.money;
                match g.call_op(op.name, &p, &v, &mut out) {
                    Ok(_) => {
                        worked.insert(op.name);
                    }
                    Err(_) => assert_eq!(g.economy.money, before, "{what}: a refused operation took or gave money"),
                }
                g.flush_mission_ops(&v, &mut out);
                g.carry(&out);
            }
            5 => {
                let id = *r.pick(&["m1", "m2", "m3"]);
                let k = r.below(5);
                what = format!("seed {seed} step {n}: mission {id} {k}");
                let _ = g.with_missions(|ms, g| match k {
                    0 | 1 => ms.start(id, g, &v, &mut out, 0),
                    2 => ms.retry(id, g, &v, &mut out).map(|_| ()),
                    3 => ms.choose(None, r.below(3), g, &v, &mut out).map(|_| ()),
                    _ => ms.skip(None, g, &v, &mut out),
                });
                if k == 4 && r.chance(0.2) {
                    g.missions.stop(id, &mut out);
                }
                g.flush_mission_ops(&v, &mut out);
                g.carry(&out);
            }
            6 if r.chance(0.3) => {
                // save, load, and load the definitions again (what the engine does)
                what = format!("seed {seed} step {n}: save and load");
                g = reload(&g);
                g.define(&defs).unwrap();
            }
            _ => {
                let dt = *r.pick(&[0.0, 0.016, 0.1, 1.0, 5.0, 40.0]);
                time += dt;
                what = format!("seed {seed} step {n}: tick {dt}");
                g.tick(dt, &v, &mut out);
            }
        }
        what.truncate(400);
        check(&g, &what);
        let _ = (g.summary(), g.missions.hud(&g, &v));
    }
}

#[test]
fn random_operations_never_break_the_state() {
    let mut worked = Default::default();
    for seed in 1..=seeds() {
        hammer(seed, 400, &mut worked);
    }
    // the random input must be good enough to get most operations to do something
    let idle: Vec<&str> = all_ops().iter().map(|(_, o)| o.name).filter(|n| !worked.contains(n)).collect();
    assert!(idle.len() * 5 < all_ops().len(), "operations that never worked: {idle:?}");
}

/// Random mission graphs, played at random. Whatever the graph, the runtime must not panic, and one
/// the validator accepts must have a way to its end that random play finds in most cases.
#[test]
fn random_missions_run_without_trouble() {
    let mut finished = 0;
    let mut valid = 0;
    for seed in 1..=300u64 {
        let mut r = Rng(seed.wrapping_mul(0x2545_F491_4F6C_DD1D) | 1);
        let n = 3 + r.below(8);
        let mut nodes = serde_json::Map::new();
        for i in 0..n {
            let to = |r: &mut Rng| format!("n{}", if r.chance(0.8) { (i + 1 + r.below(2)).min(n - 1) } else { r.below(n) });
            let node = if i == n - 1 {
                json!({"type": "end", "outcome": "x"})
            } else {
                match r.below(9) {
                    0 => json!({"type": "objective", "text": "t", "goals": [{"reach": [r.below(3) * 10, 0, 0]}, {"when": {"var": "a", "op": ">=", "value": r.below(3)}, "optional": true}], "next": to(&mut r)}),
                    1 => json!({"type": "objective", "text": "t", "mode": "any", "goals": [{"event": "bell", "next": to(&mut r)}, {"survive": 1 + r.below(4), "next": to(&mut r)}]}),
                    2 => json!({"type": "dialogue", "lines": [{"text": "a"}, {"text": "b"}], "choices": [{"text": "1", "next": to(&mut r)}, {"text": "2", "next": to(&mut r), "if": {"flag": "a"}}], "choice_seconds": 1 + r.below(3)}),
                    3 => json!({"type": "branch", "cases": [{"if": {"var": "a", "op": ">=", "value": r.below(5)}, "next": to(&mut r)}], "else": to(&mut r)}),
                    4 => json!({"type": "action", "actions": [{"do": "add", "var": "a", "amount": 1}, {"do": "money", "amount": r.below(100) as i64 - 50}], "next": to(&mut r)}),
                    5 => json!({"type": "wait", "seconds": r.below(3), "next": to(&mut r)}),
                    6 => json!({"type": "checkpoint", "next": to(&mut r)}),
                    7 => json!({"type": "random", "options": [{"next": to(&mut r)}, {"weight": r.below(3), "next": to(&mut r)}]}),
                    _ => json!({"type": "objective", "text": "t", "goals": [{"survive": 1}], "time_limit": 1 + r.below(3), "on_timeout": to(&mut r), "next": to(&mut r)}),
                }
            };
            nodes.insert(format!("n{i}"), node);
        }
        let m = Mission::parse(&json!({"id": "m", "start": "n0", "nodes": nodes})).unwrap();
        let mut g = Gameplay::default();
        let ok = validate::validate(&m, &g).ok;
        valid += ok as u32;
        g.missions.add(m.clone());
        start(&mut g, "m", &at(0.0));
        for k in 0..600 {
            let bell = [GameEvent::new("bell", json!({}))];
            let v = WorldView { engine_events: if r.chance(0.1) { &bell } else { &[] }, ..at(r.below(3) as f64 * 10.0) };
            step(&mut g, 0.3, &v);
            if r.chance(0.1) {
                let _ = g.with_missions(|ms, g| ms.choose(None, r.below(2), g, &v, &mut Out::default()));
            }
            if r.chance(0.02) {
                g = reload(&g);
            }
            check(&g, &format!("mission seed {seed} step {k}"));
            if g.missions.active.is_empty() {
                break;
            }
        }
        if ok && g.missions.completed.contains_key("m") {
            finished += 1;
        }
        let instant = |n: &NodeDef| matches!(n, NodeDef::Action { .. } | NodeDef::Branch { .. } | NodeDef::Random { .. } | NodeDef::Checkpoint { .. });
        if ok && !g.missions.completed.contains_key("m") {
            // the only excuse is a loop
            let path = &g.missions.active["m"].path;
            let mut seen = std::collections::BTreeSet::new();
            assert!(path.iter().any(|p| !seen.insert(p)) || instant(&m.nodes[path.last().unwrap()]), "seed {seed} is stuck at {:?}", path.last());
        }
    }
    assert!(valid > 100 && finished * 10 > valid * 8, "{finished} of {valid} finished");
}
