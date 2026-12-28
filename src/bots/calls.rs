use super::*;
use social::phrases::{self, Meaning};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Activity {
    Help,
    Gods,
    Demon,
    Sphinx,
    Dungeon(u16),
}

// A call and a portal in sight should suggest the same reward.
const RUNS: &[(u16, i32)] = &[
    (0x718, 0xa21),
    (0x71b, 0xa34),
    (0x71a, 0xa35),
    (0x70c, 0xa4c),
    (0x730, 0xaea),
    (crate::dungeon::tomb::PORTAL, 0xae9),
];
/// How long a caller holds the door for someone who said they were coming.
/// Dungeon portals close after 30 seconds, some of which have already passed.
const HOLD_MS: u64 = 20_000;
/// One train caller is enough for a Realm.
const TRAIN_QUIET_MS: u64 = 900_000;

/// The stat potion a dungeon is run for.
pub(super) fn reward(portal: u16) -> Option<i32> {
    let run = RUNS.iter().find(|(dungeon, _)| *dungeon == portal)?;
    Some(run.1)
}

/// The dungeons run for this stat potion.
pub(super) fn sources(potion: i32) -> impl Iterator<Item = &'static str> {
    let runs = RUNS.iter().filter(move |(_, reward)| *reward == potion);
    runs.filter_map(|(portal, _)| phrases::dungeon_name(*portal))
}

pub(super) fn announcement(portal: u16) -> Option<&'static str> {
    phrases::usual(Meaning::Call(Activity::Dungeon(portal)))
}

pub(super) fn announced_portal(call: &str) -> Option<u16> {
    match phrases::understand(call) {
        Some(Meaning::Call(Activity::Dungeon(portal))) => Some(portal),
        _ => None,
    }
}

struct Seen {
    world: i32,
    account: i32,
    activity: Activity,
    until: u64,
}
struct Opportunity {
    world: i32,
    actor: i32,
    account: i32,
    name: String,
    activity: Activity,
    until: u64,
}
#[derive(Default)]
pub(super) struct Calls {
    seen: VecDeque<Seen>,
    opportunity: Option<Opportunity>,
    answering: Option<(i32, u16, u64)>,
    /// The person this caller holds the door for.
    guest: Option<i32>,
    /// The world where someone called the train, and until when that is enough.
    train: Option<(i32, u64)>,
    pub(super) last: Option<serde_json::Value>,
}
impl Calls {
    fn record(
        &mut self,
        v: &PlayerView,
        actor: i32,
        activity: Activity,
        status: &str,
        reason: &str,
        motive: Option<&str>,
    ) {
        self.last = Some(serde_json::json!({"actor":actor,"world":v.session.world,
            "observed_ms":v.elapsed_ms,"activity":format!("{activity:?}"),
            "status":status,"reason":reason,"motive":motive}));
        tracing::info!(
            account = v.session.account,
            actor,
            world = v.session.world,
            ?activity,
            status,
            reason,
            motive,
            "public activity call decision"
        );
    }
    pub(super) fn observe(&mut self, v: &PlayerView) {
        self.seen
            .retain(|s| s.world == v.session.world && v.elapsed_ms < s.until);
        if self
            .opportunity
            .as_ref()
            .is_some_and(|o| o.world != v.session.world || v.elapsed_ms >= o.until)
        {
            let o = self.opportunity.take().expect("expired call exists");
            self.record(
                v,
                o.actor,
                o.activity,
                "expired",
                "world_changed_or_expired",
                None,
            );
        }
    }
}
impl Brain {
    /// The call in this player's own words; nothing when the Realm already heard about the train.
    pub(super) fn word_call(&mut self, v: &PlayerView, text: &str) -> Option<String> {
        let Some(meaning @ Meaning::Call(activity)) = phrases::understand(text) else {
            return Some(text.to_owned());
        };
        if activity == Activity::Gods
            && (self.calls.train)
                .is_some_and(|(world, until)| world == v.session.world && v.elapsed_ms < until)
        {
            return None;
        }
        let voice = &mut self.mind.social.voice;
        Some(voice.say(meaning, self.profile.identity, None, None, &mut self.rng))
    }

    /// "wait im coming" keeps a caller at its portal, and "nvm" sends it in.
    pub(super) fn hold_door(
        &mut self,
        actor: i32,
        text: &str,
        v: &PlayerView,
        society: &adventures::Society,
    ) -> bool {
        let Some((portal, until)) = self.portal else {
            return false;
        };
        let person = |m: &&crate::world::view::PlayerMarker| {
            m.id == actor && m.id != v.session.player && !society.inhabitant(m.account)
        };
        let Some(guest) = v.player_markers.iter().find(person) else {
            return false;
        };
        if until == u64::MAX || v.time_ms >= until {
            return false;
        }
        let me = self.mind.market.name.as_str();
        let words = phrases::addressed(text, me).unwrap_or_else(|| text.to_owned());
        match phrases::understand(&words) {
            Some(Meaning::Coming | Meaning::WaitHere) => {
                let hasty = self.profile.role == persona::Role::Rusher
                    && !self.mind.social.known(guest.account);
                let hold = if hasty { HOLD_MS / 2 } else { HOLD_MS };
                self.portal = Some((portal, v.time_ms + hold));
                let lines = if hasty {
                    ["hurry", "hurry up", "10 sec"]
                } else {
                    ["k", "k waiting", "ok hurry"]
                };
                self.remark(v, &lines);
                self.calls.guest = Some(actor);
                tracing::info!(
                    player = v.session.player,
                    guest = actor,
                    portal,
                    hold,
                    "dungeon door held for a person"
                );
            }
            Some(Meaning::Release) if self.calls.guest == Some(actor) => {
                self.enter_now(v, "guest_changed_mind")
            }
            _ => return false,
        }
        true
    }
    pub(super) fn holding_door(&self) -> bool {
        self.calls.guest.is_some()
    }
    fn remark(&mut self, v: &PlayerView, lines: &[&str]) {
        let line = lines[self.rng.gen_range(0..lines.len())];
        let shouts = phrases::Habits::of(self.profile.identity).shouts;
        let line = if shouts {
            line.to_uppercase()
        } else {
            line.into()
        };
        self.remark = Some((line, v.time_ms + 5000));
    }
    fn enter_now(&mut self, v: &PlayerView, reason: &'static str) {
        self.calls.guest = None;
        self.stop_chatting(v.elapsed_ms);
        if let Some((_, until)) = &mut self.portal {
            *until = v.time_ms;
        }
        tracing::info!(
            player = v.session.player,
            reason,
            "dungeon door no longer held"
        );
    }
    pub(super) fn meet_guest(&mut self, v: &PlayerView) {
        let (Some(guest), Some((portal, until))) = (self.calls.guest, self.portal) else {
            return;
        };
        if !v.objects.iter().any(|o| o.id == portal && o.usable) {
            self.enter_now(v, "door_closed");
            self.remark(v, &["it closed", "aw it closed", "too late it closed"]);
            return;
        }
        match v.player_markers.iter().find(|m| m.id == guest) {
            None => self.enter_now(v, "guest_left"),
            Some(m) if m.position.distance(v.position) <= 4. => {
                self.enter_now(v, "guest_arrived");
                self.remark(v, &["go", "lets go", "k go"]);
            }
            Some(_) if v.time_ms >= until => {
                self.enter_now(v, "guest_late");
            }
            Some(_) => {}
        }
    }

    pub(super) fn answering(&self, v: &PlayerView, portal: u16) -> bool {
        self.calls.answering.is_some_and(|(world, kind, until)| {
            world == v.session.world && kind == portal && v.elapsed_ms < until
        })
    }

    pub(super) fn potion_run(
        &self,
        v: &PlayerView,
        c: &Content,
        p: &VisibleObject,
    ) -> Result<bool> {
        if !RUNS.iter().any(|r| r.0 == p.kind)
            || !progression::ready(v, c, p.kind)
            || !v.character.items[4..].contains(&-1)
            || self.committed(v)
            || self.mind.market.incoming.is_some()
        {
            return Ok(false);
        }
        // A train shouldn't empty into one portal. Keep the same choice while it stays in sight.
        if !self.answering(v, p.kind)
            && self.crowd.near(v, p.position) >= 3
            && (v.session.account ^ p.id) & 3 != 0
        {
            return Ok(false);
        }
        Ok(self.call_motive(v, c, Activity::Dungeon(p.kind))?.is_some())
    }

    fn call_motive(
        &self,
        v: &PlayerView,
        c: &Content,
        activity: Activity,
    ) -> Result<Option<&'static str>> {
        let portal = match activity {
            Activity::Help => return Ok(Some("company_or_known_caller")),
            Activity::Gods | Activity::Demon | Activity::Sphinx => {
                return Ok(Some("suitable_realm_combat"));
            }
            Activity::Dungeon(portal) => portal,
        };
        let &(_, potion) = RUNS
            .iter()
            .find(|r| r.0 == portal)
            .context("unknown potion run")?;
        let stat =
            progression::potion_index(c, potion)?.context("run reward isn't a stat potion")?;
        if v.character.base_stats[stat] < c.classes[&v.character.class].caps[stat] {
            return Ok(Some("max_stat"));
        }
        if portal == crate::dungeon::tomb::PORTAL && !v.character.items[4..].contains(&potion) {
            return Ok(Some("life_for_trade"));
        }
        Ok(self
            .mind
            .market
            .needs_resource(v, c, self.mind.future_class, potion)?
            .then_some("potion_for_unfunded_item"))
    }
    fn call_rejection(
        &self,
        v: &PlayerView,
        c: &Content,
        activity: Activity,
        caller: i32,
    ) -> Result<Option<&'static str>> {
        if !v.map.allow_teleport
            || !v.lifecycle.alive
            || v.lifecycle.busy
            || v.lifecycle.death_pending
            || v.lifecycle.departing
            || v.lifecycle.quarantined
            || !matches!(v.lifecycle.output, OutputState::Live)
        {
            return Ok(Some("lifecycle_or_map"));
        }
        if v.character.items[0] < 0 || v.character.hp * 4 < v.character.stats[0] * 3 {
            return Ok(Some("health_or_weapon"));
        }
        if v.time_ms < self.next_teleport
            || v.tick < self.recover_until
            || matches!(self.goal, Goal::Recover | Goal::Dodge | Goal::Remedy(_))
        {
            return Ok(Some("cooldown_or_recovering"));
        }
        if self.committed(v) || self.mind.market.incoming.is_some() {
            return Ok(Some("ordinary_commitment"));
        }
        if !matches!(v.map.template.as_deref(), Some("realm") | Some("nexus"))
            || matches!(self.goal, Goal::Portal(id) if v.objects.iter().any(|p| p.id == id && p.usable))
        {
            return Ok(Some("ordinary_dungeon_or_world"));
        }
        if !self.plan.idle() {
            return Ok(Some("current_errand"));
        }
        if self
            .mind
            .market
            .resources(v, c, self.mind.future_class)?
            .is_some_and(|p| {
                matches!(
                    p.state,
                    pursuits::market::acquisition::AcquisitionState::Funded { .. }
                )
            })
        {
            return Ok(Some("funded_item_purchase"));
        }
        let interested = match activity {
            Activity::Help => {
                (self.profile.companions >= 6. || self.mind.social.known(caller))
                    && progression::ready(v, c, 0x717)
            }
            // Fame trains draw ambitious players of any level, not only level 20s.
            Activity::Gods | Activity::Demon => {
                v.map.template.as_deref() == Some("realm")
                    && (v.character.level == 20 && progression::ready(v, c, 0x718)
                        || self.ambitious())
            }
            Activity::Sphinx => v.map.template.as_deref() == Some("realm") && events::ready(v, c),
            Activity::Dungeon(portal) => {
                v.map.template.as_deref() == Some("realm") && progression::ready(v, c, portal)
            }
        };
        if !interested {
            return Ok(Some("activity_readiness"));
        }
        if self.call_motive(v, c, activity)?.is_none() {
            return Ok(Some("no_potion_need"));
        }
        if matches!(activity, Activity::Dungeon(_)) {
            if !v.character.items.iter().skip(4).any(|k| *k == -1) {
                return Ok(Some("no_reward_space"));
            }
            if !v.character.items.iter().skip(4).any(|k| *k == 0xa22) {
                return Ok(Some("no_health_reserve"));
            }
        }
        let weapon = c.get(v.character.items[0] as u16)?;
        let projectile = weapon
            .projectiles
            .get(&0)
            .context("weapon projectile missing")?;
        let range = projectile.speed * projectile.lifetime / 10000.;
        if v.objects.iter().any(|o| {
            if o.hp <= 0 || !c.objects[&o.kind].enemy {
                return false;
            }
            let distance = o.position.distance(v.position);
            let can_fight = progression::can_fight(v, c, o);
            let engaged = matches!(&self.goal, Goal::Fight(target) | Goal::Hunt(target) if *target == o.id)
                && distance < range * 1.3;
            // Seeing the advertised activity is not itself an ongoing fight.
            distance <= 5.
                || (!can_fight && distance < 8.)
                || (can_fight && progression::vulnerable(o) && (distance < range || engaged))
        }) {
            return Ok(Some("nearby_combat_or_danger"));
        }
        for bag in v
            .objects
            .iter()
            .filter(|o| c.objects[&o.kind].class == "Container")
        {
            if progression::pickup(v, c, bag, self.mind.future_class, Some(&self.mind.market))?
                .is_some()
            {
                return Ok(Some("useful_loot"));
            }
        }
        Ok(None)
    }
    pub(super) fn receive_call(
        &mut self,
        v: &PlayerView,
        c: &Content,
        actor: i32,
        name: &str,
        recipient: &str,
        text: &str,
    ) -> Result<()> {
        let Some(Meaning::Call(activity)) = phrases::understand(text) else {
            return Ok(());
        };
        if matches!(activity, Activity::Dungeon(portal) if !RUNS.iter().any(|r| r.0 == portal)) {
            return Ok(());
        }
        if activity == Activity::Gods && recipient.is_empty() {
            self.calls.train = Some((v.session.world, v.elapsed_ms + TRAIN_QUIET_MS));
        }
        if !recipient.is_empty()
            || actor <= 0
            || actor == v.session.player
            || self.session != (v.session.world, v.session.player, v.session.character)
        {
            self.calls.record(
                v,
                actor,
                activity,
                "declined",
                "not_public_or_current_session",
                None,
            );
            return Ok(());
        }
        // Realm chat reaches the whole Realm; minimap readers can find and teleport to any speaker on it.
        let Some(peer) = v.player_markers.iter().find(|p| {
            p.id == actor
                && p.name == name
                && p.account > 0
                && p.account != v.session.account
                && (self.crowd.knows_minimap || v.objects.iter().any(|o| o.id == actor && o.hp > 0))
        }) else {
            self.calls
                .record(v, actor, activity, "declined", "unbound_speaker", None);
            return Ok(());
        };
        let caller = peer.account;
        self.calls.observe(v);
        if self
            .calls
            .seen
            .iter()
            .any(|s| s.world == v.session.world && s.account == caller && s.activity == activity)
        {
            return Ok(());
        }
        if self.calls.seen.len() >= 32 {
            self.calls
                .record(v, actor, activity, "declined", "dedup_capacity", None);
            return Ok(());
        }
        self.calls.seen.push_back(Seen {
            world: v.session.world,
            account: caller,
            activity,
            until: v
                .elapsed_ms
                .checked_add(60_000)
                .context("public call dedup deadline overflow")?,
        });
        let rejection = if self.calls.opportunity.is_some() {
            Some("another_call_pending")
        } else if peer.position.distance(v.position) <= 7. {
            Some("already_near_caller")
        } else if !(self.crowd.bands.teleportable(v, peer.position)
            || self.ambitious() && self.crowd.near(v, peer.position) >= 3)
        {
            Some("unsafe_realm_destination")
        } else {
            self.call_rejection(v, c, activity, caller)?
        };
        let motive = if matches!(activity, Activity::Dungeon(_)) || rejection.is_none() {
            self.call_motive(v, c, activity)?
        } else {
            None
        };
        if let Some(reason) = rejection {
            self.calls
                .record(v, actor, activity, "declined", reason, motive);
            return Ok(());
        }
        let bond = self.mind.social.bond(caller);
        if self.rng.gen_bool(0.5 + 0.15 * bond as f64) {
            self.calls.opportunity = Some(Opportunity {
                world: v.session.world,
                actor,
                account: caller,
                name: name.into(),
                activity,
                until: v
                    .elapsed_ms
                    .checked_add(30_000)
                    .context("public call opportunity deadline overflow")?,
            });
            let reason = if bond > 0 {
                "ready_for_someone_known"
            } else {
                "ready_interested"
            };
            self.calls
                .record(v, actor, activity, "accepted", reason, motive);
        } else {
            self.calls
                .record(v, actor, activity, "declined", "chance", motive);
        }
        Ok(())
    }
    pub(super) fn call_target(&mut self, v: &PlayerView, c: &Content) -> Result<Option<i32>> {
        self.calls.observe(v);
        let Some(o) = self.calls.opportunity.take() else {
            return Ok(None);
        };
        // Public identity, not the claimed activity, authorizes the ordinary target lookup.
        let target = v
            .player_markers
            .iter()
            .find(|p| p.id == o.actor && p.account == o.account && p.name == o.name);
        let rejection = if o.world != v.session.world
            || target.is_none_or(|p| {
                p.position.distance(v.position) <= 7.
                    || !(self.crowd.bands.teleportable(v, p.position)
                        || self.ambitious() && self.crowd.near(v, p.position) >= 3)
            }) {
            Some("identity_safety_or_distance_changed")
        } else {
            self.call_rejection(v, c, o.activity, o.account)?
        };
        let motive = if matches!(o.activity, Activity::Dungeon(_)) || rejection.is_none() {
            self.call_motive(v, c, o.activity)?
        } else {
            None
        };
        if let Some(reason) = rejection {
            self.calls
                .record(v, o.actor, o.activity, "declined", reason, motive);
            return Ok(None);
        }
        self.calls.record(
            v,
            o.actor,
            o.activity,
            "dispatched",
            "ordinary_teleport_requested_not_joined",
            motive,
        );
        if let Activity::Dungeon(portal) = o.activity {
            self.calls.answering = Some((o.world, portal, o.until));
        }
        Ok(Some(o.actor))
    }
}

#[cfg(test)]
mod tests;
