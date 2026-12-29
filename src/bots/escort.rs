//! A person who said yes is waited for, followed through portals and let go only with a word.
use super::*;
use crate::world::Whereabouts;

/// How long a trade, the Vault or dawdling may hold up an outing.
pub(super) const PATIENCE_MS: u64 = 120_000;
/// People load the next world in seconds; whoever takes longer stayed behind.
const LOADING_MS: u64 = 20_000;
const OUTING_MS: u64 = 1_200_000;
/// Close enough in the Nexus to be walking together.
const BESIDE: f32 = 5.;
const HANDOUT_MS: u64 = 30_000;
pub(super) const HEALTH: i32 = 0xa22;

/// What this player knows about the person it is out with; survives changing worlds.
#[derive(Clone, Default)]
pub(super) struct Escort {
    pub at: Option<Whereabouts>,
    pub next_look: u64,
    character: Option<i32>,
    started: Option<u64>,
    /// Since when the two are not under way together.
    since: Option<u64>,
    told: bool,
    called: bool,
    next_handout: u64,
}
/// What to tell the person, and why the outing is over if it is.
pub(super) struct Word {
    pub lines: &'static [&'static str],
    pub over: Option<&'static str>,
}

/// The most dangerous ground a person of this level lives through.
fn band(level: i32) -> u8 {
    match level {
        20.. => 4,
        15.. => 3,
        10.. => 2,
        5.. => 1,
        _ => 0,
    }
}

impl Brain {
    /// Looks where the person is and whether the two still go together.
    pub(super) fn escort(&mut self, v: &PlayerView, at: Option<Whereabouts>) -> Option<Word> {
        let Some(guest) = self.guest() else {
            self.escort = Escort::default();
            self.crowd.bands.guest = None;
            return None;
        };
        let now = v.elapsed_ms;
        let marker = self.guest_seen(v).map(|m| m.position.distance(v.position));
        let spokesman = (self.group.as_ref()).is_some_and(|g| g.host == v.session.account);
        let escort = &mut self.escort;
        let started = *escort.started.get_or_insert(now);
        // One of them decides and speaks for all.
        let over = |over, lines| {
            spokesman.then_some(Word {
                lines,
                over: Some(over),
            })
        };
        if let Some(at) = &at {
            self.crowd.bands.guest = Some(band(at.level));
            if !at.alive || *escort.character.get_or_insert(at.character) != at.character {
                return over("person_died", &["rip", "noo rip", "aw rip"]);
            }
        }
        let busy = at.as_ref().is_some_and(|at| at.busy);
        let together = at.as_ref().is_some_and(|at| at.world == v.session.world)
            && marker.is_some_and(|d| v.map.template.as_deref() != Some("nexus") || d <= BESIDE);
        let since = if together && !busy {
            escort.since = None;
            now
        } else {
            *escort.since.get_or_insert(now)
        };
        escort.at = at;
        if now - since > PATIENCE_MS {
            tracing::info!(player = v.session.player, guest, at = ?escort.at, "outing partner went elsewhere");
            return over(
                "person_elsewhere",
                &["k im goin cya", "nvm gtg cya", "ima go cya"],
            );
        }
        if now - started > OUTING_MS && !Self::in_dungeon(v) {
            return over("outing_over", &["gtg gg", "gg gtg", "k gtg was fun"]);
        }
        let slow = !busy && now - since > 3000 && marker.is_some_and(|d| d < 12.);
        if slow && spokesman && !escort.called && v.map.template.as_deref() == Some("nexus") {
            escort.called = true;
            return Some(Word {
                lines: &["cmon", "this way", "come"],
                over: None,
            });
        }
        if busy && spokesman && !escort.told {
            escort.told = true;
            return Some(Word {
                lines: &["k ill wait", "np ill wait", "ill wait here"],
                over: None,
            });
        }
        None
    }

    /// Who drops out of the outing on a "bye": the person, for all bots with them, or else just this bot.
    pub(super) fn parting(&self, v: &PlayerView, speaker: i32) -> i32 {
        let guest = self.guest().filter(|guest| {
            (v.objects.iter()).any(|p| p.id == speaker && p.account == Some(*guest))
        });
        guest.unwrap_or(v.session.account)
    }
    /// Whether the person needs a moment to follow, or is not coming by themselves.
    fn left_behind(&self, v: &PlayerView) -> bool {
        (self.escort.since).is_some_and(|since| v.elapsed_ms - since > LOADING_MS)
    }
    /// The portal here that leads to the person.
    pub(super) fn guest_door(&self, v: &PlayerView) -> Option<(i32, Pos)> {
        self.guest()?;
        let doors = &self.escort.at.as_ref()?.doors;
        (doors.iter())
            .find(|(world, ..)| *world == v.session.world)
            .map(|(_, portal, at)| (*portal, *at))
    }
    /// Waits for the person, or goes to the world they are in; nothing while the two are free to go on.
    pub(super) fn accompany(
        &self,
        v: &PlayerView,
        s: &Scene,
        decision: &Decision,
    ) -> Option<Decision> {
        self.guest()?;
        if self.mind.market.engaged() || self.agreement.is_some() {
            return None;
        }
        let mut d = Decision {
            goal: Goal::Gather(v.session.player),
            movement: None,
            aim: None,
            item: decision.item.clone(),
            journey: None,
            chat: None,
        };
        let at = self.escort.at.as_ref();
        let here =
            (self.guest_seen(v)).filter(|_| at.is_some_and(|at| at.world == v.session.world));
        match v.map.template.as_deref() {
            Some("vault") => d.journey = Some(Journey::Nexus),
            Some("nexus") => match here {
                Some(guest) if at.is_some_and(|at| at.busy) => {
                    d.goal = Goal::Follow(guest.id);
                    if guest.position.distance(v.position) > crowds::FOLLOW_REACH {
                        d.movement = s.grid.next(v.position, guest.position);
                    }
                }
                Some(guest) => {
                    let ahead = |id| {
                        let portal = v.objects.iter().find(|p| p.id == id);
                        portal.is_some_and(|p| {
                            let own = p.position.distance(v.position);
                            own > 3. && own < p.position.distance(guest.position)
                        })
                    };
                    // Waiting at the portal itself has its own rules.
                    let leash = match self.goal {
                        Goal::Portal(id) if ahead(id) => 9.,
                        Goal::Gather(_) => 6.,
                        _ => return None,
                    };
                    if guest.position.distance(v.position) <= leash {
                        return None;
                    }
                }
                None => {
                    if let Some((portal, at)) = self.guest_door(v) {
                        d.goal = Goal::Portal(portal);
                        if v.position.distance(at) <= 2. {
                            d.journey = Some(Journey::Portal(portal));
                        } else {
                            d.movement = s.grid.towards(v.position, at);
                        }
                    }
                }
            },
            _ => {
                let at = at.filter(|_| here.is_none() && self.guest_door(v).is_none())?;
                let other_realm = v.map.template.as_deref() == Some("realm")
                    && at.realm.is_some_and(|realm| realm != v.session.world);
                if at.busy || !(other_realm || self.left_behind(v) && at.world != v.session.world) {
                    return None;
                }
                // Inside a dungeon of this Realm they come back out here.
                if at.realm == Some(v.session.world) {
                    return None;
                }
                d.journey = Some(Journey::Nexus);
            }
        }
        Some(d)
    }

    /// Where the person matters more than this player's own hunt.
    pub(super) fn keep_near(
        &mut self,
        v: &PlayerView,
        c: &Content,
        s: &Scene,
        choices: &mut Vec<(f32, Goal, Pos)>,
        decision: &mut Decision,
    ) {
        let dungeon = Self::in_dungeon(v);
        if self.guest().is_none() || !dungeon && v.map.template.as_deref() != Some("realm") {
            return;
        }
        choices.retain(|(_, goal, at)| {
            !matches!(goal, Goal::Hunt(_) | Goal::Venture) || self.crowd.bands.survivable(v, *at)
        });
        let Some(guest) = self.guest_seen(v) else {
            choices.push(match self.guest_door(v) {
                Some((portal, at))
                    if v.objects.iter().any(|o| {
                        o.id == portal && o.usable && progression::dungeon_ready(v, c, o.kind)
                    }) =>
                {
                    (104., Goal::Portal(portal), at)
                }
                Some((_, at)) if at.distance(v.position) > 3. => {
                    let (x, y) = tile(at);
                    (96., Goal::Survey(x, y), at)
                }
                // They are on their way in, or back out of a dungeon this player cannot enter.
                _ => (96., Goal::Gather(v.session.player), v.position),
            });
            return;
        };
        let (id, at) = (guest.id, guest.position);
        let distance = at.distance(v.position);
        let hurt = (v.objects.iter()).any(|o| o.id == id && o.hp > 0 && o.hp * 2 < o.max_hp);
        if hurt {
            let foe = (s.enemies.iter())
                .filter(|e| e.position.distance(at) < 8. && progression::vulnerable(e))
                .filter(|e| progression::can_fight(v, c, e))
                .min_by(|a, b| a.position.distance(at).total_cmp(&b.position.distance(at)));
            if let Some(foe) = foe {
                choices.push((150., Goal::Fight(foe.id), foe.position));
            }
            if distance <= BESIDE
                && decision.item.is_none()
                && v.elapsed_ms >= self.escort.next_handout
                && v.character.items[4..]
                    .iter()
                    .filter(|k| **k == HEALTH)
                    .count()
                    > 2
                && s.health >= 0.6
            {
                let slot = 4
                    + (v.character.items[4..].iter())
                        .position(|k| *k == HEALTH)
                        .expect("counted potions");
                decision.item = Some(Action::Drop { slot: own(v, slot) });
            }
        }
        let goal = Goal::Follow(id);
        let leash = if self.goal == goal {
            crowds::FOLLOW_REACH
        } else {
            12.
        };
        // In a dungeon whatever is at hand comes before catching up.
        let occupied = dungeon
            && (s.health < 0.75
                || choices.iter().any(|(score, goal, at)| match goal {
                    Goal::Fight(_) => *score > 60. && at.distance(v.position) < s.range,
                    Goal::Loot(_) => at.distance(v.position) < 8.,
                    _ => false,
                }));
        if distance > leash && !occupied && self.crowd.bands.survivable(v, at) {
            // The way to a dungeon's boss scores 105 once a player is on it.
            choices.push((if dungeon { 106. } else { 96. }, goal, at));
        }
    }
    // Opening chat on the same turn as the drop suppresses the inventory input.
    pub(super) fn dropped_health(&mut self, v: &PlayerView) {
        self.escort.next_handout = v.elapsed_ms + HANDOUT_MS;
        self.remark(v, &["take hp", "hp here", "take this"]);
    }
    /// A potion put down for someone hurt is theirs.
    pub(super) fn handed_out(
        &self,
        v: &PlayerView,
        bag: &crate::world::view::VisibleObject,
    ) -> bool {
        v.elapsed_ms < self.escort.next_handout && bag.contents.contains(&HEALTH)
    }
    /// Too far behind to walk back to.
    pub(super) fn guest_afar(&self, v: &PlayerView, s: &Scene) -> Option<i32> {
        let guest = self.guest_seen(v)?;
        (guest.position.distance(v.position) > 24.
            && v.map.allow_teleport
            && v.map.template.as_deref() != Some("nexus")
            && v.time_ms >= self.next_teleport
            && s.health >= 0.75
            && peaceful(&s.enemies, v.position)
            && self.crowd.bands.survivable(v, guest.position))
        .then_some(guest.id)
    }
}
