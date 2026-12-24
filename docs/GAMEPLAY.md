# Gameplay systems

The reusable systems open-world games are made of, ready to use from JSON: inventory, money and shops, property
and businesses, experience and skills, reputation and factions, crime and the police, stealth, combat,
interactions, the phone, and side activities. Missions (see [MISSIONS.md](MISSIONS.md)) use all of them through
**actions** and **conditions**, and agents use them through tools of the same names as the operations below.

Nothing here is compiled into a game. A game folder holds its definitions in `gameplay/*.json` (any number of
files, loaded in name order, reloaded whenever one changes) and its missions in `missions/*.json`. Agents load
definitions with `gameplay_define {defs, file?}`; `gameplay_state` shows everything; the whole state is saved in
save games and scenes (`"gameplay"` key). `gameplay_ids` lists every id the game knows with its name and place
(items, shops, contacts, missions, actor tags and so on): what to write in a mission, and what the mission
editor offers while you type. `examples/crime-city/` is a complete small game built this way.

## Definitions file

One JSON object; every key is optional, and definitions with the same id replace older ones:

```json
{"vars": {"chapter": 1}, "money": 200,
 "items": [...], "inventory": {...}, "shops": [...], "economy": {...}, "properties": [...],
 "progression": {...}, "factions": [...], "crimes": [...], "law": {...}, "stealth": {...},
 "weapons": [...], "combat": {...}, "interactions": [...], "contacts": [...], "activities": [...],
 "missions": [...]}
```

Lists may also be objects keyed by id. Every field is checked and mistakes come back with a "did you mean".

## Actions

Everything a mission node, dialogue choice, item, interaction, phone reply, level-up or activity medal can do.
Written as `{"do": "<action>", ...}`:

| Action | Fields | What it does |
| --- | --- | --- |
| `set` | `var`, `value` | set a world-state variable (a flag is a variable set to `true`) |
| `add` | `var`, `amount` | add to a numeric variable |
| `give_item` / `take_item` | `item`, `count` (1) | carry more or fewer |
| `money` | `amount`, `reason` | give (or with a negative amount take) money |
| `reputation` | `axis`, `amount` | move a reputation axis (respect, notoriety, a district...) |
| `faction` | `faction`, `amount` | change a faction's standing (spreads to allies and enemies) |
| `xp` | `amount`, `skill` | experience, optionally towards a skill |
| `wanted` | `level` or `add` | set or change the wanted level (0 clears it) |
| `crime` | `crime`, `witnessed` | the player commits a crime here |
| `health` | `amount` | heal or hurt the player |
| `give_weapon` | `weapon`, `ammo` | hand over a weapon |
| `property` | `property`, `owned` (true) | hand over (or take away) a property |
| `text` | `from`, `text`, `replies` | a text message, with replies that run actions |
| `call` | `from`, `lines`, `then` | an incoming call |
| `contact` | `contact` | unlock a phone contact |
| `start_mission` / `stop_mission` / `unlock_mission` | `mission` | start, stop or unlock a mission |
| `enable` | `id`, `on` (true) | switch a mission, shop, interaction or activity on or off |
| `start_activity` | `activity` | start a side activity |
| `toast` | `text`, `seconds` (3) | a short message on screen |
| `tool` | `method`, `params` | call any engine tool (`spawn_npc`, `vehicle_spawn`, `spawn_light`, `plan_settlement`, `set_settings`...) |
| `script` | `source` | run Rhai code once |
| `emit` | `event`, `data` | raise a game event (missions and scripts can wait for it) |
| `sound` | `name`, `position` | play a sound |
| `save` | `slot` ("checkpoint") | write a save game |
| `if` | `if`, `then`, `else` | do some actions only when a condition holds |

A failed action (an unknown item, not enough money) is reported as an `action_failed` event; the others still run.

## Conditions

Used by missions (`requires`, `start_when`, branches, choices, goals, `fail_if`), shops, interactions, phone
messages, stealth disguises and law zones:

| Condition | Meaning |
| --- | --- |
| `true`, `false`, `[a, b]` (all of) | constants |
| `{"all": [...]}`, `{"any": [...]}`, `{"not": c}` | combine |
| `{"flag": "met_ruth"}` | the variable is set (not false, 0, "" or missing) |
| `{"var": "trust", "op": ">=", "value": 3}` | compare a variable (default op `==`, default value `true`) |
| `{"item": "keycard", "count": 1}` | carrying at least that many |
| `{"money": 500}` | at least that much money |
| `{"rep": "respect", "value": 20}` | a reputation axis |
| `{"faction": "triads", "value": 10}` or `{"faction": "triads", "standing": "friendly"}` | faction standing or tier |
| `{"wanted": 0}` | the wanted level (default op `==`) |
| `{"level": 3}`, `{"skill": "driving", "value": 20}`, `{"health": 50}` | progress and health |
| `{"mission": "intro", "state": "done", "outcome": "helped"}` | a mission's state (done, active, failed, available, locked) and ending |
| `{"owns": "garage"}`, `{"weapon": "pistol"}`, `{"contact": "ruth"}` | owned things |
| `{"activity": "street_race", "state": "done"}` | side activity done or running |
| `{"time_between": [20, 6]}` | solar hours, wrapping past midnight |
| `{"near": [x, y, z], "radius": 10}`, `{"near_actor": "ruth", "radius": 5}` | where the player is |
| `{"dead": "marco"}` | an actor with that tag was killed (`fail_if` of a mission to keep somebody alive); the tag must be tracked by [combat](#combat) |
| `{"in_vehicle": true}`, `{"detected": true}` | driving; spotted by a guard or witness |
| `{"script": "time_of_day() > 18.0"}` | any Rhai expression |

Numbers compare with `op` (`==`, `!=`, `<`, `<=`, `>`, `>=`); the default is `>=` unless noted.

## Actors

The systems see the world through **actors**: tagged entities within 400 m of the player (at most 512, nearest
first). Tags decide roles: `civilian` and `witness` see crimes, `police` respond to them, `guard`/`police`/
`enemy`/`witness` watch for the player (stealth), `enemy`/`police`/`guard`/`fighter` have health (combat),
`cover` marks cover, and any tag (`ruth`) can be followed by a goal, an interaction or a marker. `spawn_npc
{tags: [...]}` and `spawn_entity {tags: [...]}` make actors.

## What the systems ask of the engine

The rules never touch the engine directly. They ask for **effects**, which the engine carries out after each
update: show a toast or widget, call a tool (police arrive with `spawn_npc`, guards investigate with
`npc_behave`), run a script, play a sound, teleport the player, write a save. And they report **events**
(`poll_events`), which missions can wait for: `item_bought`, `crime_reported`, `wanted_changed`,
`actor_killed`, `activity_completed`... Engine events (`entity_hit`, `npc_arrived`, `vehicle_damage`, a script's
`emit("job_taken", ...)`) reach missions and systems the same way.

Some rules join systems: shots, assaults and kills by the player are crimes (combat tells the law, one crime for
one deed), a busted player pays the fine and loses every `illegal` item, a killed actor falls over and stops
walking, and a dead player is back on their feet after 6 seconds (at the hospital, if `combat.hospital` is set),
with the police called off. Police arrive some 50 m away and out of the way, run after the player while they see
them, search where they last did, and leave the world 25 seconds after the chase is over.

## The HUD

While a game uses the framework, the engine draws a small HUD with the game UI (all of it in screenshots too):
money and what is going on, laid out like this:

- top right: money, which rolls and shows what was earned or spent; wanted stars while wanted, blinking once the police
  have lost sight and only search; the followed mission's objective with its goals, counts, distances and time left. A
  side activity takes the objective's place while it runs.
- in the world: a marker with its distance on every unmet goal that has a place, at the edge of the screen with an arrow
  when it is out of view. The minimap shows them too, with the way to the first one.
- bottom centre: dialogue with the speaker's name and numbered choices (keys `1`-`4` or the d-pad's left, right and down;
  `Enter` or the right bumper skips), a line that shrinks when the choice is timed, and the interaction prompt.
- bottom left: health when hurt, armed or wanted (blinking under a quarter), armour when worn, and stamina if the game
  keeps a variable `stamina` (and `stamina_max`, 100 by default).
- above the minimap: the weapon, its clip and reserve; a crosshair while a gun is in hand.
- left edge: a feed of notices for items, levels, perks, checkpoints, messages and losing the police. Headlines across
  the screen say that a mission starts, is complete or failed, and that the player was busted or died, with what was paid or why it failed.

For a minute after a failed mission, `Backspace` or the d-pad's up tries it again.

Nothing of it shows during a cutscene.
`gameplay_hud {on: false}` turns it off for games that draw their own from `mission_state` and `gameplay_state`.

![The gameplay HUD: money, wanted stars, an objective with goals, markers in the world, notices, health and a weapon](images/gameplay_objective.jpg)
![Dialogue with a timed choice](images/gameplay_dialogue.jpg)

## Scripts

Rhai scripts read the game state as of the start of the frame and queue changes, which run right after the
scripts: `game(op, #{...})` runs any operation below, `game_var(name)`, `set_game_var(name, value)`,
`game_flag(name)`, `money()`, `add_money(n)`, `wanted_level()`, `item_count(item)`, `give_item(item, n)`,
`take_item(item, n)`, `report_crime(crime)`, `mission_start(id)`, `mission_state(id)`, `mission_choose(index)`,
`player_level()`, `player_health()`. A script's `emit("job_taken", 1)` is a game event missions can wait for.

```rhai
// a vending machine: an entity script
fn update(dt) {
    if distance_to_player(ID) < 2.0 && action_down("interact") && money() >= 2 {
        add_money(-2);
        give_item("soda", 1);
    }
}
```

## Inventory

Inventory: item definitions, what the player carries, named containers (stashes, car trunks,
safehouse storage) and equipment slots.

Items are defined in the `items` key of the gameplay definitions, as a list of objects with an
`id`, or as an object keyed by id:

```json
{"items": [
  {"id": "medkit", "name": "Med Kit", "category": "consumable", "weight": 0.5, "max_stack": 5,
   "value": 60, "consumed_on_use": true, "use_actions": [{"do": "health", "amount": 50}]},
  {"id": "lockpick", "name": "Lockpick", "category": "tool", "weight": 0.1, "value": 20, "illegal": true},
  {"id": "vest", "name": "Kevlar Vest", "category": "clothing", "weight": 4, "value": 400, "slot": "body"}
]}
```

Fields of an item (all optional except `id`): `name`, `description`, `category` (weapon, ammo,
consumable, key, document, valuable, tool, clothing, junk or any other word), `weight` (kg),
`max_stack` (how many fit in one inventory slot; 0 = no limit), `value` (base price in money),
`illegal` (contraband the police confiscate and honest shops refuse), `use_actions` (actions run
when the item is used, see `Action`), `consumed_on_use`, `slot` (the equipment slot it goes
in), `tags` (free words other systems and conditions can look for) and `icon`.

Settings (the `inventory_configure` op, or the wrapper form `{"items": {"config": {...}, "list": [...]}}`):
`max_weight` in kg (default 30, 0 = unlimited), `max_slots` (inventory slots, default 0 =
unlimited; each stack of `max_stack` items takes one) and `slots` (equipment slot names,
default hand, body, head, legs, feet, back, accessory).

While no items are defined at all, any id can be added (quick prototyping). Once items are
defined, an unknown id is an error with a "did you mean" hint.

Containers are named stores of items that are not on the player (a stash, a car trunk, a
safehouse locker). They hold any number of items unless a weight capacity is set for them.

Items handed over by an action (a mission reward, a gift) are never lost: what does not fit
waits (`item_waiting`, and `waiting` in `inventory_state`) and is added as soon as there is room.

Events: `item_added`, `item_removed`, `item_used`, `inventory_full`, `item_waiting`, `item_dropped`,
`item_stored`, `item_retrieved`, `item_equipped`, `item_unequipped`, `items_confiscated`.

This module also holds small helpers the other systems of this framework share: `def_list`
(parse "list of objects with id, or object keyed by id"), `unknown_id` (error with a
did-you-mean) and the `arg_*` readers for operation parameters.

Operations (each is also a tool):

| Operation | What it does |
| --- | --- |
| `inventory_state` | What the player carries, its weight against the limit, equipped items and the containers that hold items. |
| `inventory_add` | Give the player items. As many as fit the carry limit are added; an `inventory_full` event reports the rest. |
| `inventory_remove` | Take items from the player. Fails if they carry fewer. |
| `inventory_use` | Use one carried item: runs its use_actions and removes it if it is consumed on use. |
| `inventory_drop` | Drop carried items at the player's position (raises `item_dropped`, which the engine may turn into a pickup). |
| `inventory_equip` | Equip a carried item in an equipment slot (the item's own slot unless one is given). |
| `inventory_unequip` | Empty an equipment slot (the item stays in the inventory). |
| `inventory_store` | Move carried items into a named container (a stash, car trunk or safehouse locker). Containers are created on first use. |
| `inventory_retrieve` | Move items from a named container to the player. All of them must fit the carry limit. |
| `inventory_container` | What a named container holds, and its weight and capacity. |
| `inventory_container_add` | Put items straight into a container (loot in a stash, goods in a trunk) without the player. Optionally set its weight capacity. |
| `inventory_items` | The item definitions, optionally only one category or tag. |
| `inventory_define` | Add or replace item definitions (a list of objects with ids, or an object keyed by id). See the inventory module docs for the fields. |
| `inventory_configure` | Change inventory settings: carry limit in kg (0 = unlimited), slot limit (0 = unlimited) and equipment slot names. |

## Money and shops

Economy: the player's money, a log of transactions, shops, and timed wages and bills.

Shops are defined in the `shops` key of the gameplay definitions (a list of objects with an
`id`, or an object keyed by id); the starting money in `money`:

```json
{"money": 500,
 "shops": [
  {"id": "gunstore", "name": "Ammu-Nation", "kind": "weapons", "position": [120, 0, -40], "radius": 6,
   "hours": [8, 22], "faction": "dealers", "buy_mult": 1.0, "sell_mult": 0.4,
   "stock": [{"item": "pistol", "price": 900, "count": 3, "restock_hours": 24},
             {"item": "ammo_9mm", "requires": {"level": 2}},
             "medkit"]},
  {"id": "fence", "name": "Back Alley Fence", "fence": true, "buy_mult": 1.5, "sell_mult": 0.6,
   "hours": [22, 4], "requires": {"flag": "met_fence"}, "stock": []}
]}
```

Shop fields (all optional except `id`): `name`, `kind`, `description`, `position` and `radius`
(metres: the player must be this close to trade unless the operation passes `remote`),
`hours` (`[open, close]` solar hours, wrapping past midnight; missing = always open),
`stock` (items the shop sells: an item id, or `{item, price, count, restock_hours, requires}`;
`price` replaces the item's value times `buy_mult`, `count` missing = unlimited, the stock
refills to `count` `restock_hours` game hours after the first sale, 0 = never),
`buy_mult` (the player pays item value x this, default 1), `sell_mult` (the shop pays item value
x this, default 0.5), `buys` (item ids, categories or tags the shop buys; missing = anything
with a value, `[]` = nothing), `requires` (a condition gating the whole shop), `faction` (prices
follow the player's standing with that faction), `fence` (buys illegal items; honest shops
refuse them). A shop switched off with `{"do": "enable", "id": "gunstore", "on": false}` is closed.

Faction prices: the price multiplier is `1 - standing x faction_per_point`, kept between
`faction_min_mult` and `faction_max_mult` (defaults 0.01, 0.5 and 1.5: -1% per point of
standing, at most half price, at worst +50%). A shop can override all three. What the shop pays
is divided by the same multiplier, and never more than the shop's own selling price.

Settings (`economy_configure`, or `{"shops": {"config": {...}, "list": [...]}}`): `max_debt`
(how far money may go below 0, default 0), the faction price settings above, and `wages` /
`bills`: `[{"id": "rent", "amount": 200, "every_hours": 168}]`, paid or charged every
`every_hours` game hours (default 24). An unpaid bill raises `bill_unpaid`.

Game time: the economy keeps its own monotonic clock of game hours (`game_hours`), advanced from
the world's `day * 24 + time_of_day`. When the time of day wraps past midnight without the day
counter moving it still counts forward; setting the clock back counts as waiting until that time
the next day. Restocks, wages, bills and property income (see `property`) all run on this clock.

Events: `money_changed`, `item_bought`, `item_sold`, `purchase_failed`, `sale_failed`,
`shop_restocked`, `wage_paid`, `bill_paid`, `bill_unpaid`.

Operations (each is also a tool):

| Operation | What it does |
| --- | --- |
| `economy_state` | The player's money, the debt limit, the game-hour clock and the last transactions. |
| `money_add` | Give (positive) or take (negative) money. Fails if the player cannot pay (beyond the debt limit). |
| `shop_list` | Every shop with whether it is open now, its distance from the player and whether the player is close enough to trade. |
| `shop_view` | One shop as the player sees it: open or closed and why, the items for sale with prices and stock, and what it would pay for each carried item. |
| `shop_buy` | Buy items at a shop: checks opening hours, distance, conditions, stock, carry room and money, then moves money and items. Raises `item_bought`, or `purchase_failed` with the reason. |
| `shop_sell` | Sell carried items to a shop at its buying price. Honest shops refuse illegal items; fences take them. Raises `item_sold`, or `sale_failed` with the reason. |
| `shop_restock` | Refill a shop's stock now, or every shop's when no shop is given. |
| `shop_define` | Add or replace shops (a list of objects with ids, or an object keyed by id). Returns warnings about unknown items. |
| `economy_configure` | Change economy settings: debt limit, faction pricing, and recurring wages and bills ([{id, amount, every_hours}]). |

## Property and businesses

Properties and businesses the player can own: safehouses, garages, apartments, clubs, car
washes, drug labs. A property can earn money every game day (kept in the property until the
player collects it), cost upkeep, store items in an inventory container, park vehicles, take
upgrades, and be raided.

Defined in the `properties` key of the gameplay definitions (a list of objects with an `id`, or
an object keyed by id):

```json
{"properties": [
  {"id": "safehouse_docks", "name": "Docks Safehouse", "kind": "safehouse", "price": 25000,
   "position": [300, 0, 120], "radius": 8, "storage": "safehouse_docks.locker", "storage_kg": 200},
  {"id": "carwash", "name": "Bubbles Car Wash", "kind": "business", "price": 80000,
   "income_per_day": 1500, "upkeep_per_day": 200, "max_stored": 10000, "requires": {"mission": "intro", "state": "done"},
   "raid_heat": 100, "heat_decay_per_day": 20, "raid_loss": 0.5,
   "upgrades": [{"id": "wax", "name": "Hot Wax Line", "price": 20000, "income_bonus": 500,
                 "actions": [{"do": "toast", "text": "Business is booming"}]}]},
  {"id": "garage_east", "kind": "garage", "price": 15000, "capacity": 4}
]}
```

Fields (all optional except `id`): `name`, `kind` (safehouse, garage, business, apartment or
any word), `description`, `price`, `position` and `radius` (collecting income, storage and
parking need the player within `radius` unless the operation passes `remote`; buying does too
when `buy_on_site` is true), `income_per_day`, `upkeep_per_day` (paid from the player's money,
or from the stored income when they cannot pay), `max_stored` (cap on uncollected income;
default 7 days of income, 0 = no cap), `capacity` (vehicle slots), `storage` (an inventory
container id) and `storage_kg` (its weight limit), `sell_fraction` (part of the price and
upgrades paid back on sale, default 0.5), `requires` (a condition to buy), `on_buy` (actions),
`upgrades` (`{id, name, price, income_bonus, upkeep_bonus, capacity_bonus, requires, actions}`),
and the raid settings `raid_heat` (heat at which the place is raided by itself; 0 = never),
`heat_decay_per_day` and `raid_loss` (fraction of stored income and stored items a raid takes,
default 0.5).

Game days follow the economy's game-hour clock (see `economy`): income and upkeep are settled
for every full 24 game hours since the property was acquired.

Events: `property_bought`, `property_purchase_failed`, `property_sold`, `property_acquired`,
`property_lost`, `property_income`, `property_upkeep_unpaid`, `property_collected`,
`property_upgraded`, `property_raided`, `vehicle_stored`, `vehicle_retrieved`.

Operations (each is also a tool):

| Operation | What it does |
| --- | --- |
| `property_state` | Owned properties with stored income, income and upkeep per day, upgrades, heat, parked vehicles and storage; and the ids still for sale. |
| `property_list` | Every defined property with its price, kind, owner status and whether the player may buy it now. |
| `property_buy` | Buy a property with the player's money (checks its condition, and the distance when it must be bought on site). Raises `property_bought` or `property_purchase_failed`. |
| `property_sell` | Sell an owned property for its sell_fraction of price and upgrades, plus its stored income. |
| `property_collect` | Collect a property's stored income (the player must be there unless remote). |
| `property_upgrade` | Buy an upgrade for an owned property; raises income or capacity and runs the upgrade's actions. |
| `property_raid` | Raid an owned property (police or rivals): takes a fraction of its stored income and stored items. Raises `property_raided`. |
| `property_heat` | Add (or with a negative amount, remove) heat on an owned property. At its raid_heat it is raided on the next update. |
| `property_give` | Hand a property to the player for free, or take it away with owned false (no money changes). |
| `property_park` | Park a vehicle in an owned garage (up to its capacity), or take it out with retrieve true. |
| `property_store` | Move carried items into an owned property's storage, or out of it with retrieve true (the player must be there unless remote). |
| `property_define` | Add or replace property definitions (a list of objects with ids, or an object keyed by id). See the property module docs for the fields. |

## Experience, levels, skills and perks

Progression: experience points and levels, skills that improve with use or with skill points,
perks with requirements, and free-form statistics.

Configured in the `progression` key of the gameplay definitions (every key optional):

```json
{"progression": {
  "curve": {"base": 100, "growth": 1.5, "max_level": 50},
  "points_per_level": 1, "points_per_spend": 5, "skill_from_xp": 0.1,
  "every_level": [{"do": "health", "amount": 100}],
  "rewards": {"5": [{"do": "money", "amount": 1000}, {"do": "unlock_mission", "mission": "heist"}]},
  "skills": [{"id": "driving", "name": "Driving", "max": 100, "gain": 1.0},
             {"id": "shooting"}, {"id": "stamina", "start": 10}],
  "perks": [{"id": "steady_aim", "name": "Steady Aim", "level": 5, "skills": {"shooting": 25}, "cost": 1,
             "actions": [{"do": "set", "var": "perk_steady_aim", "value": true}]},
            {"id": "marathon", "skills": {"stamina": 50}, "auto": true}]
}}
```

Levels: the player starts at level 1. Going from level n to n+1 takes `base * n^growth` XP
(`xp` is the lifetime total). Each level-up gives `points_per_level` skill points and queues
the `every_level` actions plus that level's `rewards`. Because adding XP only changes this
system, the queued actions wait in `pending_rewards` until `apply_rewards` runs them (the
framework calls it once per update).

Skills: free-form ids (driving, shooting, stealth, stamina, strength, lung, flying,
charisma...). While no skills are defined any id works, each from 0 to 100; once skills are
defined, unknown ids are errors. A skill rises by use (`skill_use`: `gain x amount x (1 - value /
max)`, so the higher it is the slower it grows), by spending skill points (`points_per_spend`
each, no slow-down), and by XP given for that skill (`skill_from_xp` per XP point, with the same
slow-down as use).

Perks: `level`, minimum `skills`, other `perks` and an optional `requires` condition; unlocking
costs `cost` skill points (default 1) and queues the perk's `actions`. `auto` perks unlock by
themselves, for free, as soon as their level, skill and perk requirements hold (an auto perk
with a `requires` condition only unlocks through `perk_unlock`).

Stats: any named counter (kills, distance_driven, headshots...) via `stat_add`.

Events: `xp_gained`, `level_up`, `skill_up` (a skill passed a whole number), `perk_unlocked`,
`points_spent`.

Operations (each is also a tool):

| Operation | What it does |
| --- | --- |
| `progression_state` | Level, XP and progress to the next level, unspent skill points, skills, perks and stats. |
| `xp_add` | Give experience points, optionally also training a skill. Level-ups raise `level_up`; their reward actions run on the next update. |
| `skill_use` | The player used a skill (drove, shot, swam...): it improves by its gain times amount, more slowly the higher it is. |
| `skill_spend` | Spend unspent skill points on a skill (each point adds points_per_spend, default 5). |
| `perk_unlock` | Unlock a perk if its level, skill, perk and condition requirements hold and the player has the skill points; its actions run on the next update. |
| `perk_list` | Every perk with whether it is unlocked, what it still needs and its cost. |
| `stat_add` | Add to a named statistic such as kills or distance_driven (created at 0). |
| `progression_set_level` | Set the level directly (testing, cheats). XP becomes the minimum for that level; no rewards or points are given. |
| `progression_define` | Change the XP curve, level rewards, skills and perks (the same object as the `progression` definition key; keys left out keep their values). |

## Reputation and factions

Player reputation and factions.

Reputation has two parts:
- **Axes**: free-form numbers such as `respect`, `notoriety`, `police` or a district name
  (`downtown`). Any action or crime can move any axis; the first change creates it. Every axis is
  clamped to the configured range (default -100..100).
- **Factions**: gangs, the police, corporations. Each has a name, a map colour, a territory
  (circles on the map), relations to the other factions (-100 hated .. 100 sworn allies), and a
  standing towards the player that moves with what the player does. Standing falls into named
  tiers (default `hostile < -50 <= unfriendly < -10 <= neutral < 10 <= friendly < 50 <= allied`).
  Helping or hurting one faction spreads to its allies (who share the feeling) and its enemies
  (who feel the opposite): `share = relation / 100 * amount * spread` (spread default 0.5).

JSON (the `factions` key of the game definitions). A list or an object keyed by id is a list of
factions; an object with a `factions` key also carries the settings:

```json
{"tiers": [{"name": "hostile", "min": -100}, {"name": "unfriendly", "min": -50}, {"name": "neutral", "min": -10},
           {"name": "friendly", "min": 10}, {"name": "allied", "min": 50}],
 "range": [-100, 100], "spread": 0.5, "hostile_on_sight": -50,
 "axes": {"respect": 0, "notoriety": 0},
 "factions": [
  {"id": "triads", "name": "Red Triads", "color": "#c0392b", "standing": -5,
   "territory": [{"center": [120, 0, -300], "radius": 150}],
   "relations": {"police": -80, "dockers": 40}},
  {"id": "police", "name": "City Police", "color": "#2e86de", "standing": 0, "hostile_on_sight": -30},
  {"id": "dockers", "name": "Dock Union", "color": "#f1c40f"}
 ]}
```

Relations are symmetric unless both sides give their own value. `hostile_on_sight` is the
standing below which members of a faction attack the player when they see them (`is_hostile`).

Events: `reputation_changed` {axis, old, value, amount}, `faction_changed` {faction, old, value,
amount, old_tier, tier, via?}, `tier_changed` {faction, old_tier, tier, rising}.

Operations (each is also a tool):

| Operation | What it does |
| --- | --- |
| `reputation_state` | The player's reputation axes and every faction's standing, tier and hostility. |
| `reputation_change` | Move a reputation axis such as respect, notoriety or a district name by an amount (clamped to the range). |
| `reputation_faction_change` | Change how a faction feels about the player. Allies of the faction get a share of the change and enemies the opposite. |
| `reputation_faction` | Everything about one faction: definition, standing, tier, hostility, allies and enemies. |
| `reputation_set_relation` | Set how two factions feel about each other (-100 enemies .. 100 allies), in both directions. |
| `reputation_territory` | Which faction's territory a point is in (the player's position if none is given). |
| `reputation_define` | Add or replace factions (list or object keyed by id), optionally with settings (tiers, range, spread, hostile_on_sight, axes). |

## Crime, witnesses and the police

Crimes, witnesses, the wanted level, police response, pursuit and search.

How it plays:
1. Something commits a crime (`{"do": "crime", "crime": "theft"}`, the `law_commit` operation,
   or entering a restricted zone). Actors tagged as witnesses (`civilian`, `witness`, `police`)
   within the crime's witness radius who can see the spot become witnesses.
2. A police witness reports at once. A civilian reports after the crime's `report_delay`, unless
   they are gone by then (killed, scared off, out of the world): every pending report is tied to
   a witness id that must still be in the world view. Crimes that do not need a witness
   (`needs_witness: false`) are reported at once.
3. A report adds the crime's heat. Heat crosses `thresholds` to raise the wanted level (0..5
   stars), never above the crime's `max_stars`. The police know where the crime happened.
4. While wanted, police are dispatched (`spawn_npc` calls by star, see `response`), every police
   actor that sees the player (within `sight_range`, line of sight) updates the last known
   position, and when none sees the player the search starts: a circle around the last known
   position that grows with time. Staying outside it and unseen for `evade_seconds_per_star` x
   stars clears the wanted level; hiding inside it works too, at a quarter of the speed. When
   every officer is dead or gone, more are sent after three `dispatch_interval`s. Standing
   still next to an officer for `busted_seconds` gets the player busted (the engine glue takes
   the fine and every `illegal` item). `wanted_bribe` drops one star for `bribe_cost_per_star` x
   stars, taken from the player's money.
5. At 0 stars heat slowly decays. Reported crimes move reputation: the crime's `faction` (default
   `police`) loses `anger` standing (default heat / 4) and each `reputation` axis moves.

JSON: `crimes` (a list or an object keyed by id) and `law` (settings, all optional):

```json
{"crimes": [
  {"id": "smuggling", "name": "Smuggling", "heat": 25, "max_stars": 3, "witness_radius": 30,
   "report_delay": 6, "needs_witness": true, "fine": 1500, "faction": "police",
   "reputation": {"notoriety": 4}},
  {"id": "speeding", "heat": 3, "max_stars": 1, "police_only": true, "report_delay": 0}],
 "law": {
  "thresholds": [10, 35, 70, 120, 200],
  "response": [{"stars": 1, "units": 2, "profile": "runner"},
               {"stars": 4, "units": 8, "profile": "soldier", "vehicles": true, "helicopters": true}],
  "sight_range": 60, "evade_seconds_per_star": 10, "bribe_cost_per_star": 1000,
  "zones": [{"id": "army_base", "center": [800, 0, -200], "radius": 120, "crime": "trespass",
             "requires": {"item": "army_pass"}}]}}
```

If the game defines no crimes, a default catalog is used: trespass, theft, assault,
vehicle_theft, vandalism, armed_robbery, murder, cop_killing, hit_and_run, speeding,
reckless_driving, shots_fired, carrying_illegal. The first `crimes` definition replaces that catalog.

Zones: entering one commits its crime once, unless `requires` holds (a pass, a uniform). Zone
conditions need the whole game state, so they are evaluated by `law_tick`; `Law::tick` on
its own treats them as unmet (and `true`/`false` constants as written).

Events: `crime_committed`, `crime_reported`, `report_cancelled`, `wanted_changed`,
`police_dispatched`, `player_spotted`, `search_started`, `wanted_cleared` (reason: evaded,
busted, bribe, set), `busted`, `wanted_bribed`, `law_error`.

Operations (each is also a tool):

| Operation | What it does |
| --- | --- |
| `law_state` | The wanted level, heat, pursuit phase (calm, pursuit, search), last known position, search radius and pending witness reports. |
| `law_crimes` | The crime catalog: heat, max stars, witness radius, report delay, fine and reputation effects of each crime. |
| `law_commit` | Commit a crime at a position (the player's by default). Witnesses nearby may report it, raising the wanted level. |
| `law_define_crimes` | Add or replace crimes (list or object keyed by id). The first definition replaces the default catalog. |
| `law_configure` | Change law settings such as thresholds, police response, search and evade times, bribe cost or restricted zones. Keys not given are kept. |
| `wanted_set` | Set the wanted level directly, 0 to 5 stars (0 clears it). |
| `wanted_bribe` | Pay off the police to drop one star. Costs the bribe cost per star x current stars, taken from the player's money; refused when they cannot pay. |

## Stealth and perception

Perception and detection: guards, police, enemies and witnesses notice the player by sight and
by sound.

Every actor with an observer tag (default `guard`, `police`, `enemy`, `witness`) has:
- **Sight**: a vision cone (`fov` degrees, `range` metres) plus a short all-round `peripheral_range`.
  Ranges shrink in the dark (at light 0 they are `dark_factor` x normal) and change with the
  player's stance: crouched x`crouch`, running x`run`, in a vehicle x`vehicle`. Line of sight is
  checked with the world view.
- **Hearing**: noise engine events (`gunshot`, `explosion`, `noise`, with `{position, loudness}`
  where loudness is the radius in metres) and the player's footsteps (radius by stance: running,
  walking, crouched).
- **A detection meter** 0..1 that rises while the player is visible (faster when close and in
  the middle of the cone) and falls when not. Footsteps raise it only up to `hearing_cap`.

States: `unaware` -> `suspicious` (meter >= `suspicious`; the observer looks) -> `searching` (goes
to the last sighting or noise, asked for with an `npc_behave` call) -> `alerted` (meter reaches
1: the player is detected). An alerted observer that loses the player for `lose_seconds` goes
back to searching; searching ends after `calm_down` seconds without news.

Disguises and allowed areas: `rules` list `{tag, allowed}`; while `allowed` (a condition, e.g.
wearing the right uniform) holds, observers with that tag ignore the player (they still hear
gunshots). Conditions need the game state, so `stealth_tick` evaluates them; `Stealth::tick`
on its own only honours rules whose condition is a constant.

```json
{"stealth": {"observer_tags": ["guard", "police"], "fov": 110, "range": 35, "peripheral_range": 8,
  "rise_rate": 1.2, "decay_rate": 0.2, "suspicious": 0.35, "calm_down": 10,
  "footsteps": {"run": 12, "walk": 5, "crouch": 1.5},
  "noise_kinds": {"gunshot": 60, "explosion": 120, "noise": 15},
  "rules": [{"tag": "guard", "allowed": {"item": "guard_uniform"}}]}}
```

Events: `observer_suspicious`, `observer_alerted`, `observer_lost_player`, `observer_calmed`,
`noise_heard`, `detected` (the first observer is alerted), `undetected` (none is any more).

Operations (each is also a tool):

| Operation | What it does |
| --- | --- |
| `stealth_state` | Whether the player is detected, and how many observers are alerted, searching or suspicious, with their detection meters. |
| `stealth_observer` | The perception state of one observer actor by id. |
| `stealth_noise` | Make a noise (a thrown bottle, a distraction) that observers within its loudness radius hear on the next frame and go to investigate. |
| `stealth_configure` | Change perception settings (fov, ranges, rates, footsteps, noise kinds, disguise rules). Keys not given are kept. |
| `stealth_reset` | Make every observer unaware again and clear detection. |

## Combat

Combat: health, armour, weapons, damage, cover and a small utility AI helper.

The player is a `Fighter` with health, armour, regeneration (up to a cap, after a delay
without damage), resistances per damage type and a downed / dead state. NPCs become fighters
when an actor with one of the tracked tags (`fighter`, `enemy`, `police`, `guard` by default)
appears in `view.actors`; their health comes from a per-tag table.

There is no real ballistics here. A shot resolves with a deterministic hit chance from the
distance, the weapon's spread, the shooter's skill and the target's cover, then a roll from the
system's own seeded random number generator. Line of sight comes from `WorldView::can_see`.

Weapons (the `weapons` key of the gameplay definitions; a list with `id`s or an object keyed by
id). Every field but `kind` is optional: missing fields come from the kind's preset.

```json
{"weapons": [
  {"id": "pistol", "name": "9mm Pistol", "kind": "pistol", "damage": 25, "range": 50, "falloff_start": 20,
   "fire_rate": 3, "spread": 3, "clip": 12, "reload": 1.4, "ammo": "ammo_9mm", "noise": 40, "illegal": false},
  {"id": "bat", "kind": "melee", "damage": 30},
  {"id": "grenade", "kind": "thrown", "blast_radius": 6}
],
 "combat": {"health_by_tag": {"police": 120, "boss": 400}, "armor_by_tag": {"police": 50},
            "track_tags": ["enemy", "police", "guard", "boss"], "armor_absorb": 0.7,
            "hospital": [12, 0, -80], "downed_seconds": 10,
            "player": {"max_health": 150, "regen_cap": 60, "resist": {"fall": 0.5}},
            "cover": [{"position": [4, 0, 2], "facing": 90, "height": "high"}]}}
```

Kinds: melee, pistol, smg, rifle, shotgun, sniper, explosive, thrown. Damage types: bullet,
melee, explosion, fire, fall, vehicle. Armour absorbs `armor_absorb` of bullet, melee and
explosion damage while it lasts. Explosives and thrown weapons hurt everything within
`blast_radius` of the impact (the player too).

Reserve ammo is kept per weapon (`owned`); the loaded clip in `clips`. A weapon with an `ammo`
item also loads from that inventory item when its reserve runs dry.

Events: `weapon_given`, `weapon_equipped`, `weapon_fired`, `noise` {position, loudness},
`weapon_reload_started`, `weapon_reloaded`, `weapon_empty`, `actor_damaged`, `actor_killed`
{id, tags, weapon, by, type, position, crime}, `player_damaged`, `player_downed`,
`player_revived`, `player_died`, `player_respawned`, `player_healed`. Shots, damage and kills by the player carry a
`crime` hint (`shots_fired`, `assault`, `murder`, `cop_killing`; configurable) that the glue may
pass to the law system.

Operations (each is also a tool):

| Operation | What it does |
| --- | --- |
| `combat_state` | The player's health, armour, weapons and ammo, and the tracked NPC fighters. |
| `combat_fire` | Fire the player's equipped weapon at an actor id, at a point, or along a direction (default: where the player faces). Respects fire rate, ammo and reloading, and raises weapon_fired, noise, actor_damaged and actor_killed. |
| `combat_reload` | Reload the equipped weapon from its reserve (and its ammo item in the inventory). |
| `combat_equip` | Equip an owned weapon, or holster with no weapon. |
| `combat_give_weapon` | Give the player a weapon and reserve ammo (or more ammo for one they own). |
| `combat_damage` | Apply damage to the player or an actor (scripts, traps, engine events). Armour and resistances apply. |
| `combat_heal` | Heal the player (revives a downed player), and optionally give armour. |
| `combat_cover` | Find the best cover near a position against a threat position. Cover is good when it lies between the fighter and the threat. |
| `combat_decide` | Utility AI for an NPC: scores attack, take_cover, reload, flee, advance and call_backup from its health, ammo, distance to the player, cover and allies, and returns the best. Pass an actor id, or the inputs directly. |
| `combat_npc_attack` | Resolve one shot from an NPC at the player with a weapon definition, using the player's cover, stance and distance. |
| `combat_respawn` | Bring the player back with full health (at the hospital, if configured). Raises player_respawned. |

## Interactions

Interactions: contextual actions the player triggers near something (open a door, pick up a
bag, talk to a vendor, sit, get in a car). Each is plain data:

```json
{"interactions": [
  {"id": "back_door", "prompt": "{interact} Open the door", "position": [12, 0, -4], "kind": "door",
   "radius": 2, "facing": 60, "hold": 0.5, "once": true,
   "requires": {"item": "keycard"},
   "actions": [{"do": "set", "var": "door_open", "value": true}, {"do": "sound", "name": "door_open"}]},
  {"id": "talk_ruth", "prompt": "{talk} Talk to Ruth", "actor": "ruth", "action": "talk", "kind": "talk",
   "actions": [{"do": "start_mission", "mission": "meet_contact"}]},
  {"id": "atm", "prompt": "{interact} Use the ATM", "entity": 4012, "cooldown": 5, "kind": "use",
   "actions": [{"do": "money", "amount": 20}]}
]}
```

Where it is: exactly one of `position` [x, y, z], `entity` (an entity id that is in
`view.actors`) or `actor` (a tag: follows the nearest actor with it). The player must be within
`radius` metres (default 2, horizontal; at most 3 m above or below) and look within `facing`
degrees of it (default 60; 0 turns the check off). The player triggers it with the input action
`action` (default `interact`): a press (rising edge), or held for `hold` seconds. `cooldown`
seconds must pass between uses; `once` makes it single-use; `requires` is a condition.
`kind` (door, pickup, talk, buy, sit, enter_vehicle, use...) is a hint for animations and UI.

Each frame the single best candidate (closest, then best aligned) gets the focus: `focus()`
returns its id, prompt (with button tokens like `{interact}` for the glue to replace) and hold
progress 0..1.

Which tick to call: `interact_tick` (a free function with the whole `Gameplay`) evaluates
`requires` and runs the actions of the interactions used; prefer it. `Interactions::tick`
ignores `requires` (the framework's older call); its fired actions come from `take_fired`.

Events: `interaction_focused` {id, prompt, kind}, `interaction_unfocused` {id},
`interacted` {id, kind, by}.

Operations (each is also a tool):

| Operation | What it does |
| --- | --- |
| `interact_use` | Use an interaction by id as if the player triggered it (runs its actions, raises interacted). Checks that it is enabled, off cooldown, not used up and its requires condition; force skips those checks; near also demands the player be in reach. |
| `interact_add` | Define (or replace) one interaction from its JSON definition. |
| `interact_remove` | Remove an interaction by id. |
| `interact_list` | Every interaction with where it is, how far the player is, whether it is available (and why not), and the current focus. |

## Phone

The phone: contacts, text messages with replies, incoming and outgoing calls, scheduled
messages and the list of apps the phone UI shows.

The `contacts` key of the gameplay definitions takes either a list (or id-keyed object) of
contacts, or an object with `contacts`, `scheduled` and `apps`:

```json
{"contacts": {
  "contacts": [
    {"id": "ruth", "name": "Ruth", "number": "555-0142", "portrait": "ui/ruth.png",
     "call_actions": [
       {"if": {"mission": "meet_contact", "state": "done"}, "lines": ["Good work. Lay low."]},
       {"lines": ["Meet me at the diner."], "actions": [{"do": "start_mission", "mission": "meet_contact"}]}]},
    {"id": "fixer", "name": "The Fixer", "hidden": true}
  ],
  "scheduled": [
    {"id": "ruth_hello", "from": "ruth", "text": "Call me when you land.", "when": {"flag": "arrived"},
     "replies": [{"text": "On my way", "actions": [{"do": "set", "var": "ruth_waiting", "value": true}]}]},
    {"id": "morning_news", "from": "news", "text": "Traffic is bad today.", "at_hour": 8, "once": false}
  ],
  "apps": ["map", "contacts", "messages", "camera", "bank"]
}}
```

Hidden contacts appear after a `contact` action (`{"do": "contact", "contact": "fixer"}`).
Calling a contact runs the first `call_actions` entry whose `if` holds: its `lines` become
`phone_line` events and its `actions` run; with no match nobody answers. Incoming calls (the
`call` action) ring until the player answers or declines (ops `phone_answer`,
`phone_decline`); answering plays the lines and then runs the call's `then` actions. A text's
replies run their actions when the player picks one (`phone_reply`).

Actions the phone has to run wait in `pending` and run in `Phone::tick` (which the framework
calls with the whole `Gameplay`) or at once in the ops. `phone_tick` is the same as the
framework's take-out-and-tick, for glue that wants a single call.

Events: `text_received`, `text_replied`, `call_incoming`, `call_answered`, `call_declined`,
`call_ended`, `phone_line`, `contact_unlocked`.

Operations (each is also a tool):

| Operation | What it does |
| --- | --- |
| `phone_state` | The phone as the player sees it: contacts, inbox (with indexes for phone_reply), ringing calls, the call log and apps. |
| `phone_reply` | Send one of a text's replies; its actions run at once. |
| `phone_answer` | Answer the ringing call (the oldest, or the one from a contact): its lines play as phone_line events, then its actions run. |
| `phone_decline` | Decline the ringing call (the oldest, or the one from a contact). |
| `phone_call` | Call a contact in the list: the first of its call_actions whose condition holds plays (lines and actions), or nobody answers. |
| `phone_read` | Mark a message read, or every message when no index is given. |

## Side activities and minigames

Side activities and minigames: street races, time trials, deliveries, collection hunts,
survival challenges, bounty hunts and custom event-scored games, all as data.

```json
{"activities": [
  {"id": "harbor_race", "name": "Harbor Sprint", "kind": "race", "start": [10, 0, 5], "start_radius": 4,
   "checkpoints": [[50, 0, 5], [90, 0, -30], [10, 0, 5]], "checkpoint_radius": 8, "laps": 2,
   "in_vehicle": true, "opponents": 3, "time_limit": 240,
   "medal_by": "time", "medals": {"gold": 90, "silver": 120, "bronze": 160},
   "rewards": {"gold": [{"do": "money", "amount": 2000}], "silver": [{"do": "money", "amount": 1000}],
               "bronze": [{"do": "money", "amount": 400}]},
   "on_complete": [{"do": "xp", "amount": 50, "skill": "driving"}]},
  {"id": "pizza_run", "kind": "delivery", "pickup": [0, 0, 0], "dropoff": [200, 0, 40], "item": "pizza", "time_limit": 90},
  {"id": "graffiti", "kind": "collection", "points": [[1, 0, 1], [40, 0, 3], [70, 0, -20]], "repeatable": false},
  {"id": "hold_the_roof", "kind": "survival", "seconds": 60, "area": [0, 10, 0], "area_radius": 15},
  {"id": "bounty", "kind": "hunt", "tag": "bounty_target", "count": 3},
  {"id": "stunts", "kind": "custom", "time_limit": 120, "target_score": 500,
   "scoring": [{"event": "vehicle_jump", "points": 100}, {"event": "near_miss", "where": {"kind": "bus"}, "points": 25}]}
]}
```

Kinds and what completes them:
- `race` / `time_trial`: pass the `checkpoints` in order, `laps` times (`in_vehicle` fails a
  run after 10 s on foot; `opponents` is for the UI only).
- `delivery`: reach `pickup` (optional; `item` is given there), then `dropoff` (`item` taken).
  Losing the item fails the run.
- `collection`: reach every point of `points` in any order (or `count` of them), or carry
  `count` more of `item` than at the start.
- `survival`: stay alive for `seconds`, inside `area`/`area_radius` if set (5 s grace outside).
- `hunt`: kill `count` actors with `tag` (`actor_killed` events).
- `custom`: `scoring` rules ({event, where, points}) add up; done at `target_score`, or when
  `time_limit` runs out if there is no target.

A delivery that fails or is stopped takes its item back. Starting an activity with an action
ends the one that is running; the `activity_start` operation refuses instead.

Every kind may have `time_limit` (fail when it runs out; custom without a target ends there),
`fail_if` (a condition), `requires` (to start), `start`/`start_radius` (a marker for the glue),
`repeatable` (default true), `on_start`, `on_complete`, `on_fail`, and medals: `medal_by` time
(lower is better; the default) or score (higher is better; the default for custom and survival),
thresholds `medals: {gold, silver, bronze}` and the `rewards` per medal (a run gets only the
list of the medal it earned). Best results, attempts and a local top-10 leaderboard are saved.

Only one activity runs at a time. Progress comes from `view.player_pos` and from the events of
the frame: `view.engine_events` plus the game events other systems raised earlier in the same
update (like the missions see them).

Actions (rewards, on_start...) are queued in `pending`: `Activities::tick` runs them at its end
through the `Gameplay` it gets. The framework calls it with the activities taken out of `g`,
so a reward that starts another activity would reach the placeholder: `activities_tick` puts
the activities back first and is the better call for the glue.

Events: `activity_started`, `checkpoint_passed`, `activity_progress`, `activity_completed`
{id, medal, time, score, new_record, rank}, `activity_failed` {id, reason}.

Operations (each is also a tool):

| Operation | What it does |
| --- | --- |
| `activity_start` | Start a side activity by id (only one runs at a time). Checks it is enabled, repeatable or not done yet, and its requires condition. |
| `activity_abort` | Stop the running activity (it counts as failed with reason 'aborted'). |
| `activity_state` | The running activity: time, time left, checkpoint or count, score and the next marker. |
| `activity_list` | Every activity with its kind, start marker, whether it can start now (and why not), best results, attempts and leaderboard. |
