//! Big Realm bosses need a party: a few of the fit run there and wait outside the fight, the others teleport to whoever
//! arrived, and they go in together. Who waits in vain leaves it, unless a few can wear it down.
use super::*;

/// More than this at one boss only empties the Godlands.
const CROWD: usize = 10;
/// Small trains get their members killed, so nobody leaves one this size.
const KEPT_TRAIN: usize = 5;
/// Whoever is this close has arrived; teleports to them land outside most of the boss's fire.
const ARRIVED: f32 = 30.;
/// Whoever is this close is fighting it.
const FIGHTING: f32 = 14.;
/// Where the first to arrive wait for the others.
const RING: f32 = 27.;
/// Those who teleport follow the first arrival one after another within this time.
const TRICKLE_MS: f32 = 45_000.;
/// How long a party that is too small waits or fights on, and how long its boss is left alone then.
const PATIENCE_MS: u64 = 90_000;
pub(super) const ASIDE_MS: u64 = 300_000;
/// How long a call counts for whoever answers it.
pub(super) const CALLED_MS: u64 = 120_000;
/// Whoever stands this close to a crystal helps to break it.
const BESIDE: f32 = crate::world::PLAYER_VIEW_RADIUS;
pub(super) const LOST_LANDS: u16 = 0xd50;
pub(super) const SPHINX: u16 = 0xd54;
pub(super) const SKULL_SHRINE: u16 = 0xd56;
pub(super) const CUBE_GOD: u16 = 0xd59;
const PENTARACT_TOWER: u16 = 0xd5e;
pub(super) const PENTARACT: u16 = 0xd5f;
pub(super) const HERMIT: u16 = 0xd61;
pub(super) const GHOST_SHIP: u16 = 0xe37;
pub(super) const RED_DEMON: u16 = 0x668;
/// Heals itself every 5 seconds unless 50,000 damage broke it by then; its prisoner is the boss.
pub(super) const CRYSTAL: u16 = 0x935;
const PRISONER: u16 = 0x941;

/// How many it takes, from fights of geared bots in a simulated Realm. Live: lone bots circled Pentaracts for an hour,
/// whose towers grow back unless all five fall within 15 seconds.
pub(super) fn party(kind: u16) -> usize {
    match kind {
        CRYSTAL => 12,
        SKULL_SHRINE | SPHINX | PENTARACT | PENTARACT_TOWER => 4,
        CUBE_GOD => 5,
        HERMIT | LOST_LANDS => 6,
        // Not even nine bots took a tenth of its health.
        GHOST_SHIP => usize::MAX,
        _ => 1,
    }
}

/// Wounds stay, so in those fights even one or two got somewhere, and hardly any died.
fn wears_down(kind: u16) -> bool {
    matches!(kind, SKULL_SHRINE | CUBE_GOD | SPHINX)
}

#[derive(Default)]
pub(super) struct Rally {
    boss: i32,
    crystal: bool,
    seen: u64,
    reached: Option<u64>,
    going: bool,
    /// Since when this player has stood at the boss with too few others.
    short: Option<u64>,
    waited: bool,
    /// Said at the crystal that it takes more players.
    asked: bool,
    /// When this player calls the others to the crystal.
    pub recall: Option<u64>,
    pub holding: bool,
}
/// A boss somebody called: what, who, and until when it counts.
#[derive(Clone, Copy)]
pub(super) struct Called {
    pub kind: u16,
    pub actor: i32,
    pub until: u64,
    /// This player has the boss in view, so it need not look for the caller any more.
    pub seen: bool,
}
impl Rally {
    pub fn joins(&self, boss: i32) -> bool {
        self.going && self.boss == boss
    }
}

/// Everyone rolls once per boss, for how soon they feel like going and for who stays with the train.
fn roll(boss: i32, id: i32) -> f32 {
    let seed = (boss as u64) << 32 | id as u64;
    rand::rngs::StdRng::seed_from_u64(seed).gen_range(0.0..1.0)
}

impl Brain {
    /// Whether this player is one of those who stay with the train when a boss draws the others away.
    pub(super) fn train_needs(&self, v: &PlayerView, boss: i32) -> bool {
        let train = self.crowd.train(v);
        let own = roll(boss, v.session.player);
        train.aboard
            && train.members.len() > 1
            && train
                .members
                .iter()
                .filter(|m| roll(boss, m.0) > own)
                .count()
                < KEPT_TRAIN
    }
    fn arrived(&self, v: &PlayerView, boss: Pos) -> usize {
        (self.crowd.markers(v))
            .filter(|p| p.position.distance(boss) < ARRIVED)
            .count()
    }
    /// Enough players stand here for this boss, or somebody is fighting it whom one more helps.
    pub(super) fn party_met(&self, v: &PlayerView, boss: &VisibleObject) -> bool {
        self.arrived(v, boss.position) + 1 >= party(boss.kind)
            || self.crowd.markers(v).any(|p| {
                (wears_down(boss.kind) || self.mind.market.people.contains(&p.id))
                    && p.position.distance(boss.position) < FIGHTING
            })
    }
    /// Whoever passes such a boss, or waits for the others, does not start on it alone.
    pub(super) fn leaves_alone(&self, v: &PlayerView, enemy: &VisibleObject) -> bool {
        if enemy.kind == CRYSTAL {
            return !self.rally.joins(enemy.id);
        }
        party(enemy.kind) > 1
            && (self.rally.holding || !self.rally.going)
            && !self.party_met(v, enemy)
    }
    pub(super) fn called(&self, v: &PlayerView, kind: u16) -> bool {
        (self.calls.boss).is_some_and(|b| b.kind == kind && v.elapsed_ms < b.until)
    }
    /// The crystal, or its prisoner, that this player was called to, has started on or sees a person shoot at.
    fn crystal<'a>(&self, v: &'a PlayerView) -> Option<&'a VisibleObject> {
        v.objects.iter().find(|o| {
            matches!(o.kind, CRYSTAL | PRISONER)
                && o.hp > 0
                && o.position.distance(v.position) < BESIDE
                && !self.unreachable.contains_key(&o.id)
                && (self.rally.crystal
                    || self.called(v, CRYSTAL)
                    || (o.kind == PRISONER || o.hp < o.max_hp)
                        && v.player_markers.iter().any(|p| {
                            self.mind.market.people.contains(&p.id)
                                && p.position.distance(o.position) < FIGHTING
                        }))
        })
    }
    /// Whom to teleport to for a boss somebody called: the caller where nothing hurts yet, otherwise whoever stands
    /// outside its fire, or nobody, and then this player walks.
    pub(super) fn way_to_boss(
        &self,
        v: &PlayerView,
        kind: u16,
        caller: Pos,
        actor: i32,
    ) -> Option<i32> {
        if caller.distance(v.position) < BESIDE {
            return None;
        }
        if matches!(kind, CRYSTAL | RED_DEMON) {
            return Some(actor);
        }
        (self.crowd.nearest_to(v, caller, |_| true)).map(|p| p.id)
    }
    /// Where the caller of a boss is that this player has yet to see.
    pub(super) fn unseen_boss<'a>(
        &self,
        v: &'a PlayerView,
    ) -> Option<&'a crate::world::view::PlayerMarker> {
        let called = self
            .calls
            .boss
            .filter(|b| !b.seen && v.elapsed_ms < b.until)?;
        (v.player_markers.iter())
            .find(|p| p.id == called.actor && p.position.distance(v.position) > 6.)
    }
    /// Whoever passes a crystal with enough players about calls them to it, once in a while.
    fn find_crystal(&mut self, v: &PlayerView, c: &Content) {
        let about = self
            .crowd
            .markers(v)
            .filter(|p| bands::in_godlands(v, p.position));
        if v.elapsed_ms >= self.calls.crystal_told
            && v.objects
                .iter()
                .any(|o| o.kind == CRYSTAL && o.position.distance(v.position) < BESIDE)
            && about.count() >= party(CRYSTAL)
            && events::ready(v, c)
            && !self.spoken_for(v)
            && self.rng.gen_ratio(1, 200)
        {
            self.calls.crystal_told = v.elapsed_ms + ASIDE_MS * 3;
            self.calls.boss = Some(Called {
                kind: CRYSTAL,
                actor: v.session.player,
                until: v.elapsed_ms + CALLED_MS,
                seen: true,
            });
        }
    }
    /// Everyone near helps to break a crystal, which until then hardly hurts; only the geared stay for its prisoner.
    fn weigh_crystal(&mut self, v: &PlayerView, c: &Content, crystal: &VisibleObject) {
        if self.rally.boss != crystal.id {
            self.rally = Rally {
                boss: crystal.id,
                seen: v.time_ms,
                crystal: true,
                recall: (self.calls.boss)
                    .filter(|b| b.actor == v.session.player && crystal.kind == CRYSTAL)
                    .map(|_| v.time_ms),
                ..Rally::default()
            };
        }
        let there = (self.crowd.markers(v))
            .filter(|p| p.position.distance(crystal.position) < FIGHTING)
            .count();
        let fit = events::equipped(v, c);
        self.rally.going = !self.spoken_for(v) && (crystal.kind == CRYSTAL || fit);
        if crystal.kind == PRISONER || !self.rally.going {
            return;
        }
        let since = v.time_ms - self.rally.seen;
        if since >= PATIENCE_MS / 2 && !self.rally.asked {
            self.rally.asked = true;
            // One speaks for all of them.
            let first = |id: i32| roll(crystal.id, id);
            let speaks = (self.crowd.markers(v))
                .filter(|p| p.position.distance(crystal.position) < FIGHTING)
                .filter(|p| !self.mind.market.people.contains(&p.id))
                .all(|p| first(p.id) > first(v.session.player));
            if speaks {
                self.remark(
                    v,
                    &[
                        "need more ppl",
                        "not enough ppl",
                        "we need more ppl",
                        "need like 5 more",
                    ],
                );
                self.rally.recall = Some(v.time_ms + 4000);
            }
        }
        if since >= 2 * PATIENCE_MS {
            tracing::info!(
                account = v.session.account,
                there,
                "autonomous crystal given up"
            );
            self.unreachable.insert(crystal.id, v.time_ms + ASIDE_MS);
            self.calls.boss = None;
            self.rally = Rally::default();
        }
    }
    /// Makes up this player's mind about the event its arrow points at.
    pub(super) fn weigh_rally(&mut self, v: &PlayerView, c: &Content) {
        if let Some(called) = &mut self.calls.boss {
            called.seen |= v.objects.iter().any(|o| o.kind == called.kind);
        }
        self.find_crystal(v, c);
        if let Some(crystal) = self.crystal(v) {
            return self.weigh_crystal(v, c, crystal);
        }
        let Some(boss) = v.objects.iter().find(|o| {
            v.quest == Some(o.id) && crate::quest::EVENT_BOSSES.contains(&o.kind) && o.hp > 0
        }) else {
            self.rally = Rally::default();
            return;
        };
        if self.rally.boss != boss.id {
            self.rally = Rally {
                boss: boss.id,
                seen: v.time_ms,
                ..Rally::default()
            };
        }
        let distance = boss.position.distance(v.position);
        let there = self.arrived(v, boss.position);
        if self.rally.going {
            self.rally.going = events::equipped(v, c) && !self.spoken_for(v);
            if self.rally.waited || self.party_met(v, boss) {
                self.rally.short = None;
            } else if distance <= RING {
                self.rally.short.get_or_insert(v.time_ms);
            }
            self.rally.holding = self.rally.short.is_some() && distance >= 20.;
            if (self.rally.short).is_some_and(|since| v.time_ms >= since + PATIENCE_MS) {
                tracing::info!(
                    account = v.session.account,
                    boss = boss.kind,
                    there,
                    starts = wears_down(boss.kind),
                    "autonomous boss rush waited in vain"
                );
                if wears_down(boss.kind) {
                    (self.rally.waited, self.rally.holding) = (true, false);
                } else {
                    self.unreachable.insert(boss.id, v.time_ms + ASIDE_MS);
                    self.rally = Rally::default();
                }
            }
            return;
        }
        if there > 0 {
            self.rally.reached.get_or_insert(v.time_ms);
        }
        let own = roll(boss.id, v.session.player);
        let called = self.called(v, boss.kind);
        let quick = self.profile.role == persona::Role::Rusher
            || quests::hunts_quests(&self.profile)
            || v.character.base_stats[4] >= 50;
        let due = match self.rally.reached {
            // Took its time over the call already.
            _ if called => v.time_ms,
            Some(at) => at + (own * TRICKLE_MS) as u64,
            // The near and the quick are first on the road.
            None => self.rally.seen + (own * distance * if quick { 200. } else { 800. }) as u64,
        };
        self.rally.going = v.time_ms >= due
            && there < CROWD
            && (party(boss.kind) <= CROWD || self.party_met(v, boss))
            && events::ready(v, c)
            && !self.spoken_for(v)
            && !self.unreachable.contains_key(&boss.id)
            && (called || !self.train_needs(v, boss.id));
        if self.rally.going {
            let how = match self.rally.reached {
                Some(_) => "follows",
                None => "runs",
            };
            tracing::info!(
                account = v.session.account,
                boss = boss.kind,
                distance,
                there,
                how,
                waited_ms = v.time_ms - self.rally.seen,
                "autonomous boss rush"
            );
        }
    }
}
