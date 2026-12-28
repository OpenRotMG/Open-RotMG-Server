use super::*;

use serde::Serialize;

/// How long a person is left alone by all bots together after one asked them along.
const INVITE_AGAIN_MS: u64 = 30 * 60_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Purpose {
    Equipment,
    Experience,
    Speed,
}
impl Purpose {
    pub(super) fn description(self) -> &'static str {
        match self {
            Self::Equipment => "look for better gear together",
            Self::Experience => "level up together",
            Self::Speed => "hunt for a Snake Pit and earn a Speed potion",
        }
    }
    pub(super) fn public_ready(self, p: &crate::world::view::VisibleObject, c: &Content) -> bool {
        self != Self::Speed
            || (p.level.is_some_and(|l| l >= 14)
                && p.max_hp >= 350
                && p.hp * 4 >= p.max_hp * 3
                && p.equipped.first().is_some_and(|k| {
                    *k >= 0 && c.objects[&(*k as u16)].tier.is_some_and(|t| t >= 4)
                }))
    }
    pub(super) fn ready(self, v: &PlayerView, c: &Content) -> bool {
        ready(v, c) && (self != Self::Speed || progression::ready(v, c, self.portal()))
    }
    pub fn portal(self) -> u16 {
        match self {
            Self::Equipment | Self::Experience => 0x717,
            Self::Speed => 0x718,
        }
    }
}
#[derive(Clone, Debug)]
pub(super) struct Member {
    pub account: i32,
    pub name: String,
}
#[derive(Clone, Debug)]
pub(super) struct Adventure {
    pub members: Vec<Member>,
    pub purpose: Purpose,
    pub until: u64,
    pub finished: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Phase {
    Seeking,
    Preparing,
    Adventuring,
    Regrouping,
    Finished,
}
impl Adventure {
    pub(super) fn phase(&self, v: &PlayerView) -> Phase {
        if self.finished {
            Phase::Finished
        } else if matches!(v.map.template.as_deref(), Some("nexus") | Some("vault")) {
            Phase::Preparing
        } else if self.members.iter().any(|m| {
            m.account != v.session.account
                && !v.objects.iter().any(|o| o.account == Some(m.account))
        }) {
            Phase::Regrouping
        } else {
            Phase::Adventuring
        }
    }
}
#[derive(Clone, Debug)]
pub(super) struct Offer {
    pub from: Member,
    pub to: Member,
    pub purpose: Purpose,
    pub until: u64,
    pub(super) answer_started: bool,
}
#[derive(Clone, Debug)]
pub(super) enum Plan {
    Invite { peer: Member, purpose: Purpose },
    Answer(Offer),
}
impl Plan {
    pub(super) fn validate_owner(&self, owner: i32) -> Result<()> {
        match self {
            Self::Invite { peer, .. } => ensure!(
                owner > 0 && peer.account > 0 && owner != peer.account,
                "invalid invitation owner or recipient"
            ),
            Self::Answer(offer) => ensure!(
                offer.from.account > 0
                    && offer.to.account > 0
                    && offer.from.account != offer.to.account
                    && (owner == offer.from.account || owner == offer.to.account),
                "invitation does not belong to controller"
            ),
        }
        Ok(())
    }
}
/// A person's offer and the bot that took it up.
#[derive(Clone)]
pub(super) struct Deal {
    pub bot: i32,
    pub dealer: String,
    pub person: String,
    pub text: String,
    /// What the bot gives and what the person pays, once that is agreed.
    pub terms: Option<[String; 2]>,
    pub until: u64,
    pub made: std::time::Instant,
}
#[derive(Default)]
pub(crate) struct Society {
    actors: BTreeSet<i32>,
    offers: Vec<Offer>,
    trips: Vec<Adventure>,
    pub(super) cooldown: BTreeMap<i32, u64>,
    friends: BTreeMap<i32, BTreeSet<i32>>,
    ignored: BTreeMap<i32, BTreeSet<i32>>,
    next_call: u64,
    pub(super) speech: dialogue::PublicSpeech,
    pub(super) yielding: BTreeSet<i32>,
    /// The bot each person is talking with, so only one of them answers.
    talking: BTreeMap<i32, (i32, u64)>,
    /// The offers of each person that a bot took up, by what was offered.
    deals: BTreeMap<(i32, String), Deal>,
    /// Invitations each person got since they last said anything, and from when the next is welcome.
    invited: BTreeMap<i32, (u8, u64)>,
    /// Bots that would walk out on whoever starts talking to them now.
    leaving: BTreeSet<i32>,
    pub(super) refusals: refusals::Refusals,
    pub(super) pleas: BTreeMap<i32, social::Pleas>,
    pub(super) chatter: chatter::Stage,
}
impl Society {
    pub(super) fn register(&mut self, account: i32, lists: crate::store::AccountLists) {
        self.actors.insert(account);
        // Ordinary lock lists survive avatar death and already participate in release backups.
        self.friends
            .insert(account, lists[0].iter().copied().take(4).collect());
        self.ignored.insert(account, lists[1].clone());
    }
    pub(super) fn inhabitant(&self, account: i32) -> bool {
        self.actors.contains(&account)
    }
    pub(super) fn invites_person(&self, plan: &Plan) -> bool {
        matches!(plan, Plan::Invite { peer, .. } if !self.inhabitant(peer.account))
    }
    /// Live, Dec 28 2026: one silent person got 37 of 41 invitations in three hours.
    fn invitable(&self, person: i32, now: u64) -> bool {
        let invited = self.invited.get(&person);
        // A restart forgets who was asked just before it; `now` counts from there.
        now >= INVITE_AGAIN_MS
            && invited.is_none_or(|(unanswered, next)| *unanswered < 2 && *next <= now)
    }
    /// This person said something in public or to a bot.
    pub(crate) fn heard_from(&mut self, person: i32) {
        if let Some((unanswered, _)) = self.invited.get_mut(&person) {
            *unanswered = 0;
        }
    }
    pub(super) fn talk(&mut self, person: i32, bot: i32, until: u64) {
        self.release(bot);
        self.talking.insert(person, (bot, until));
    }
    /// Lets another bot answer whoever this one was talking with.
    pub(super) fn release(&mut self, bot: i32) {
        self.talking.retain(|_, (b, _)| *b != bot);
    }
    pub(super) fn set_leaving(&mut self, bot: i32, leaving: bool) {
        if leaving {
            self.leaving.insert(bot);
        } else {
            self.leaving.remove(&bot);
        }
    }
    pub(super) fn leaving(&self, bot: i32) -> bool {
        self.leaving.contains(&bot)
    }
    pub(super) fn partner(&self, person: i32, now: u64) -> Option<i32> {
        self.talking
            .get(&person)
            .filter(|(_, until)| *until > now)
            .map(|(bot, _)| *bot)
    }
    pub(super) fn deal(&mut self, person: i32, deal: Deal) {
        self.deals.insert((person, deal.text.clone()), deal);
    }
    /// Who has this offer. Live, Dec 28 2026: a person's next offer hid the last, so others took that up again.
    pub(super) fn dealer(&self, person: i32, text: &str, now: u64) -> Option<i32> {
        let deal = self.deals.get(&(person, text.to_owned()))?;
        (deal.until > now).then_some(deal.bot)
    }
    /// The last offer of the person called `name` that a bot is dealing with.
    pub(super) fn deal_with(&self, name: &str, now: u64) -> Option<&Deal> {
        let deals = self.deals.values();
        (deals.filter(|d| d.person == name && d.until > now)).max_by_key(|d| d.made)
    }
    pub(super) fn drop_deal(&mut self, person: i32, bot: i32) {
        self.deals.retain(|(p, _), d| *p != person || d.bot != bot);
    }
    /// The offer is met: nobody else takes it up, but the same words later are a new one.
    pub(super) fn close_deal(&mut self, person: i32, until: u64) {
        for ((p, _), deal) in &mut self.deals {
            if *p == person {
                deal.until = until.min(deal.until);
            }
        }
    }
    /// What `bot` agreed to has been traded or called off.
    pub(super) fn end_terms(&mut self, bot: i32) {
        for deal in self.deals.values_mut().filter(|d| d.bot == bot) {
            deal.terms = None;
        }
    }
    pub(super) fn friend(&self, account: i32, peer: i32) -> bool {
        self.friends
            .get(&account)
            .is_some_and(|f| f.contains(&peer))
    }
    pub(super) fn unregister(&mut self, account: i32) {
        self.leave(account);
        self.actors.remove(&account);
        self.friends.remove(&account);
        self.ignored.remove(&account);
        self.cooldown.remove(&account);
        self.release(account);
        self.deals.retain(|_, deal| deal.bot != account);
        self.leaving.remove(&account);
        self.yielding.remove(&account);
        self.chatter.forget(account);
    }
    pub(super) fn leave(&mut self, account: i32) {
        self.offers
            .retain(|o| o.from.account != account && o.to.account != account);
        for trip in &mut self.trips {
            trip.members.retain(|p| p.account != account);
        }
        self.trips.retain(|t| !t.members.is_empty());
        tracing::info!(account, "autonomous adventure released");
    }
    fn expire(&mut self, now: u64) {
        self.offers.retain(|o| o.until > now);
        self.trips.retain(|t| {
            if t.until <= now {
                tracing::info!(
                    members = ?t.members,
                    finished = t.finished,
                    "autonomous adventure expired"
                );
                false
            } else {
                true
            }
        });
    }
    pub(super) fn group(&mut self, account: i32, now: u64) -> Option<Adventure> {
        self.expire(now);
        self.trips
            .iter()
            .find(|t| t.members.iter().any(|p| p.account == account))
            .cloned()
    }
    fn occupied(&self, account: i32) -> bool {
        self.trips
            .iter()
            .any(|t| t.members.iter().any(|m| m.account == account))
    }
    pub(super) fn outgoing(&mut self, account: i32, now: u64) -> Option<Offer> {
        self.expire(now);
        self.offers
            .iter()
            .find(|o| o.from.account == account)
            .cloned()
    }
    pub(super) fn next(
        &mut self,
        brain: &Brain,
        v: &PlayerView,
        content: &Content,
        language: bool,
    ) -> Option<Plan> {
        let now = v.elapsed_ms;
        self.expire(now);
        if brain.agreement.is_some() || v.lifecycle.busy {
            return None;
        }
        let controlled = self.actors.contains(&v.session.account);
        if let Some(o) = self
            .offers
            .iter_mut()
            .find(|o| o.to.account == v.session.account && controlled && !o.answer_started)
        {
            if !v.objects.iter().any(|p| {
                p.account == Some(o.from.account) && p.position.distance(v.position) <= 12.
            }) {
                return None;
            }
            o.answer_started = true;
            self.cooldown.insert(v.session.account, now + 90000);
            let plan = Plan::Answer(o.clone());
            if o.purpose == Purpose::Speed && brain.prefers_godlands(v) {
                let owner = o.to.clone();
                self.apply(owner, plan, false, now);
                return None;
            }
            return Some(plan);
        }
        if now < self.next_call
            || self
                .cooldown
                .get(&v.session.account)
                .is_some_and(|t| *t > now)
            || self
                .offers
                .iter()
                .any(|o| o.from.account == v.session.account)
            || !ready(v, content)
        {
            return None;
        }
        let trip = self
            .trips
            .iter()
            .find(|t| t.members.iter().any(|m| m.account == v.session.account));
        if trip.is_some_and(|t| t.finished || t.members.len() >= 6) {
            return None;
        }
        let purpose = if let Some(trip) = trip {
            trip.purpose
        } else if [0, 2].iter().any(|s| {
            v.character.items[*s] < 0
                || content.objects[&(v.character.items[*s] as u16)]
                    .tier
                    .is_some_and(|t| t < 4)
        }) {
            Purpose::Equipment
        } else if v.character.level < 14 {
            Purpose::Experience
        } else if !brain.prefers_godlands(v)
            && progression::ready(v, content, 0x718)
            && v.character.base_stats[4] < content.classes[&v.character.class].caps[4]
        {
            Purpose::Speed
        } else {
            return None;
        };
        let peer = v
            .objects
            .iter()
            .filter(|p| {
                p.account.is_some_and(|a| {
                    a != v.session.account
                        && !self.occupied(a)
                        && self.cooldown.get(&a).is_none_or(|until| *until <= now)
                        && (self.actors.contains(&a)
                            || language
                                && self.invitable(a, now)
                                && (brain.conversing(a, now) || brain.lingering(p.id, now)))
                }) && !self
                    .ignored
                    .get(&v.session.account)
                    .is_some_and(|list| p.account.is_some_and(|a| list.contains(&a)))
                    && purpose.public_ready(p, content)
                    && p.hp > 0
                    && p.position.distance(v.position) <= 10.
                    && !self.offers.iter().any(|o| {
                        Some(o.to.account) == p.account || Some(o.from.account) == p.account
                    })
            })
            .max_by_key(|p| {
                let a = p.account.expect("filtered identity");
                let friend = usize::from(self.friend(v.session.account, a));
                let bond = brain.mind.social.bond(a).max(friend) as u64;
                let variation = ((now / 90000)
                    ^ (a as u64).wrapping_mul(2654435761)
                    ^ v.session.account as u64)
                    % 64;
                (24 * bond + variation, std::cmp::Reverse(p.id))
            })?;
        self.next_call = now + 5000;
        self.cooldown.insert(v.session.account, now + 90000);
        Some(Plan::Invite {
            peer: Member {
                account: peer.account.expect("filtered identity"),
                name: peer.name.clone(),
            },
            purpose,
        })
    }
    pub(super) fn validate(&self, owner: i32, plan: &Plan, now: u64) -> Result<()> {
        plan.validate_owner(owner)?;
        let purpose = match plan {
            Plan::Invite { purpose, .. } => *purpose,
            Plan::Answer(o) => o.purpose,
        };
        let organizer = match plan {
            Plan::Invite { .. } => owner,
            Plan::Answer(o) => o.from.account,
        };
        ensure!(
            self.trips
                .iter()
                .find(|t| t.members.iter().any(|m| m.account == organizer))
                .is_none_or(|t| !t.finished && t.members.len() < 6 && t.purpose == purpose),
            dialogue::Obsolete("outing_no_longer_recruiting")
        );
        match plan {
            Plan::Invite { peer, .. } => ensure!(
                !self.occupied(peer.account)
                    && (self.inhabitant(peer.account) || self.invitable(peer.account, now))
                    && !self.offers.iter().any(|o| o.until > now
                        && [o.from.account, o.to.account]
                            .iter()
                            .any(|a| *a == owner || *a == peer.account)),
                dialogue::Obsolete("invitation_no_longer_available")
            ),
            Plan::Answer(offer) => ensure!(
                self.offers
                    .iter()
                    .any(|o| o.from.account == offer.from.account
                        && o.to.account == offer.to.account
                        && o.until == offer.until
                        && o.purpose == offer.purpose
                        && o.until > now)
                    && !self.occupied(offer.to.account),
                dialogue::Obsolete("invitation_expired_or_committed_elsewhere")
            ),
        }
        Ok(())
    }
    pub(super) fn apply(&mut self, owner: Member, plan: Plan, joined: bool, now: u64) {
        match plan {
            Plan::Invite { peer, purpose } => {
                tracing::info!(
                    account = owner.account,
                    peer = peer.account,
                    ?purpose,
                    "autonomous adventure offered"
                );
                if !self.inhabitant(peer.account) {
                    let (unanswered, next) = self.invited.entry(peer.account).or_default();
                    *unanswered += 1;
                    *next = now + INVITE_AGAIN_MS;
                }
                self.offers.push(Offer {
                    from: owner,
                    to: peer,
                    purpose,
                    until: now + 60000,
                    answer_started: false,
                });
            }
            Plan::Answer(offer) => {
                self.offers.retain(|o| {
                    o.from.account != offer.from.account && o.to.account != offer.to.account
                });
                if joined {
                    tracing::info!(account=offer.from.account,peer=offer.to.account,?offer.purpose,"autonomous adventure joined");
                    if let Some(trip) = self
                        .trips
                        .iter_mut()
                        .find(|t| t.members.iter().any(|p| p.account == offer.from.account))
                    {
                        trip.members.push(offer.to);
                    } else {
                        self.trips.push(Adventure {
                            members: vec![offer.from, offer.to],
                            purpose: offer.purpose,
                            until: now + 600000,
                            finished: false,
                        });
                    }
                } else {
                    tracing::info!(account = owner.account, "autonomous adventure declined");
                }
            }
        }
    }
    /// Wording is presentation only: without it the outing still happens, with no canned speech.
    pub(super) fn settle_silently(
        &mut self,
        owner: Member,
        plan: Plan,
        v: &PlayerView,
        c: &Content,
    ) {
        let (purpose, peer) = match &plan {
            Plan::Invite { peer, purpose } => (*purpose, peer.account),
            Plan::Answer(o) => (o.purpose, o.from.account),
        };
        let ready = purpose.ready(v, c)
            && v.objects
                .iter()
                .any(|p| p.account == Some(peer) && purpose.public_ready(p, c));
        if let Err(error) = self.validate(owner.account, &plan, v.elapsed_ms) {
            tracing::info!(account = owner.account, peer, %error, "silent adventure plan obsolete");
        } else if ready || matches!(plan, Plan::Answer(_)) {
            tracing::info!(
                account = owner.account,
                peer,
                ?purpose,
                ready,
                "adventure plan settled without wording"
            );
            self.apply(owner, plan, ready, v.elapsed_ms);
        }
    }
    pub(super) fn remember(&mut self, account: i32, peer: i32) -> bool {
        let friends = self
            .friends
            .get_mut(&account)
            .expect("registered social account");
        if friends.contains(&peer) || friends.len() >= 4 {
            return false;
        }
        friends.insert(peer);
        true
    }
    pub(super) fn completed(
        &mut self,
        account: i32,
        v: &PlayerView,
        previous: [u64; 2],
    ) -> Vec<i32> {
        let Some(trip) = self
            .trips
            .iter_mut()
            .find(|t| t.members.iter().any(|p| p.account == account))
        else {
            return vec![];
        };
        let n = usize::from(trip.purpose == Purpose::Speed);
        if !v.lifecycle.alive
            || v.lifecycle.death_pending
            || [v.character.pirate_caves, v.character.snake_pits][n] <= previous[n]
        {
            return vec![];
        }
        let peers: Vec<_> = trip
            .members
            .iter()
            .filter(|p| {
                p.account != account
                    && v.objects
                        .iter()
                        .any(|o| o.account == Some(p.account) && o.hp > 0)
            })
            .map(|p| p.account)
            .collect();
        trip.finished = true;
        trip.until = trip.until.min(v.elapsed_ms + 10000);
        tracing::info!(account, ?peers, "autonomous adventure objective cleared");
        peers
    }
}
#[cfg(test)]
#[test]
fn all_bots_together_invite_a_person_every_half_hour_and_a_silent_one_twice() {
    const MINUTE: u64 = 60_000;
    let member = |account| Member {
        account,
        name: format!("P{account}"),
    };
    for (peer, speaks, expected) in [
        (50, false, vec![0, 30]),
        (50, true, vec![0, 30, 60, 90, 120]),
        // Bots ask each other without words, as often as before.
        (9, false, (0..=120).step_by(5).collect()),
    ] {
        let mut society = Society::default();
        society.actors.extend(1..10);
        let mut asked = vec![];
        for minute in (0..=120).step_by(5) {
            let now = minute * MINUTE;
            society.expire(now);
            let owner = member(1 + minute as i32 / 5 % 8);
            let plan = Plan::Invite {
                peer: member(peer),
                purpose: Purpose::Equipment,
            };
            if society.validate(owner.account, &plan, now).is_ok() {
                society.apply(owner, plan, false, now);
                asked.push(minute);
                if speaks {
                    society.heard_from(peer);
                }
            }
        }
        assert_eq!(asked, expected, "speaks: {speaks}");
    }
}
#[cfg(test)]
#[test]
fn of_two_people_the_better_known_one_is_more_likely_to_get_the_invitation() {
    let (c, mut v) = quest_tests::fixture();
    v.objects.clear();
    v.character.items[0] = -1;
    for id in [50, 60] {
        let mut p = quest_tests::fixture().1.objects.remove(0);
        (p.id, p.account, p.name) = (id, Some(id), format!("P{id}"));
        (p.kind, p.hp, p.position) = (v.character.class, 100, v.position);
        v.objects.push(p);
    }
    use social::Interaction::*;
    let moments = [Talked, Adventured, BeatBoss];
    let invited = [0, 1, 3].map(|shared| {
        let mut brain = Brain::new(ARCHETYPES[0], &v);
        brain.company = [(50, 0), (60, 0)].into();
        for moment in &moments[..shared] {
            (brain.mind.social).remember(&v, 60, "P60".into(), moment.clone(), 0);
        }
        let mut chosen = 0;
        for window in 1..=64 {
            v.elapsed_ms = window * 90_000;
            let plan = Society::default().next(&brain, &v, &c, true);
            let Some(Plan::Invite { peer, .. }) = plan else {
                panic!("nobody invited: {plan:?}")
            };
            chosen += usize::from(peer.account == 60);
        }
        chosen
    });
    assert!(
        (16..=48).contains(&invited[0]) && invited[0] < invited[1] && invited[2] == 64,
        "{invited:?}"
    );
}
#[cfg(test)]
#[test]
fn godlands_farmer_does_not_start_or_accept_a_speed_outing() {
    let (c, mut v) = quest_tests::fixture();
    v.character.level = 20;
    v.character.items[2] = 2656;
    let target = &mut v.objects[0];
    target.kind = v.character.class;
    target.position = center((12, 10));
    target.account = Some(2);
    target.level = Some(20);
    target.hp = 500;
    target.max_hp = 500;
    target.equipped.clone_from(&v.character.items);
    let mut society = Society::default();
    society.actors.extend([1, 2]);
    let mut brain = Brain::new(ARCHETYPES[0], &v);
    brain.crowd.bands.observe(
        &v,
        &c,
        &mut brain.mind.godlands,
        true,
        brain.profile.identity,
    );
    assert!(progression::ready(&v, &c, 0x718));
    assert!(society.next(&brain, &v, &c, false).is_none());
    for (account, person) in [(2, false), (3, true)] {
        let peer = Member {
            account,
            name: "Peer".into(),
        };
        let purpose = Purpose::Equipment;
        assert_eq!(
            society.invites_person(&Plan::Invite { peer, purpose }),
            person
        );
    }
    society.apply(
        Member {
            account: 2,
            name: "Peer".into(),
        },
        Plan::Invite {
            peer: Member {
                account: 1,
                name: "Farmer".into(),
            },
            purpose: Purpose::Speed,
        },
        false,
        v.elapsed_ms,
    );
    assert!(society.next(&brain, &v, &c, false).is_none());
    assert!(society.offers.is_empty() && society.trips.is_empty());
}

pub(super) fn ready(v: &PlayerView, content: &Content) -> bool {
    v.character.level >= 1
        && matches!(v.map.template.as_deref(), Some("realm") | Some("nexus"))
        && v.character.hp * 4 >= v.character.stats[0] * 3
        && v.character.mp * 3 >= v.character.stats[1]
        && !v.objects.iter().any(|o| {
            content.objects[&o.kind].enemy && o.hp > 0 && o.position.distance(v.position) < 6.
        })
}
impl Brain {
    pub(super) fn adventure_request(
        &self,
        plan: Plan,
        v: &PlayerView,
        content: &Content,
        friend: bool,
    ) -> Result<dialogue::Request> {
        let Plan::Invite { peer, purpose } = &plan else {
            anyhow::bail!("bots answer each other's invitations without words");
        };
        let actor = v
            .objects
            .iter()
            .find(|o| o.account == Some(peer.account))
            .context("invitation peer no longer visible")?;
        let allowed = [dialogue::Intent::Invite];
        let memories = self.memories(peer.account, friend);
        let peer_now = conversation::Peer::seen(actor)?;
        let scene = self.scene(v, content, &peer_now, &memories, &allowed, Some(format!(
            "You want to {} and {} is right here. You have not asked yet, so nothing is agreed.\n",
            purpose.description(), peer.name
        )))?;
        let payload = serde_json::json!({"scene":scene,"speaker":{"name":peer.name},"allowed_intents":allowed,"automatic":true,"message":""});
        Ok(dialogue::Request {
            speaker: actor.id,
            name: peer.name.clone(),
            session: self.session,
            created: std::time::Instant::now(),
            payload,
            plan: Some(plan),
            answer: None,
            whisper: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_is_invited_until_a_restart_is_half_an_hour_ago() {
        let mut society = Society::default();
        assert!(
            !society.invitable(5, INVITE_AGAIN_MS - 50),
            "asked just before it?"
        );
        assert!(society.invitable(5, INVITE_AGAIN_MS));
        society.invited.insert(5, (2, 0));
        assert!(
            !society.invitable(5, INVITE_AGAIN_MS),
            "two went unanswered"
        );
    }
}
