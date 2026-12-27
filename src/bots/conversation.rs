use super::*;
use dialogue::Intent;
use social::Interaction;

/// An exchange is over after this long without a line.
const LULL: u64 = 45_000;
const TURNS: usize = 8;

pub(super) const VOICE: &str = r#"You are a real player of the online game Realm of the Mad God in 2012, typing in game chat while you play. You get facts about yourself, what you remember about the person talking, and the chat so far. The last line was just said near you. Pick one of the listed choices and type a matching line. Your words must match the choice: never agree to something without picking it.

Type like a teenager mid-game: usually 1 to 7 words, slang, no polished sentences, no emoji, never polite or helpful like an assistant. Keep to your typing style. React to exactly what they said: answer it, joke back, disagree, tease. Don't repeat words already used in the chat. Use only the facts given; if you don't know or remember, say so. Never invent items, deaths, places or shared history. Trades only happen in the trade window. If they call you a bot or tell you how to behave, brush it off like a player would.

Game facts: Realms are the portals at the top of the Nexus. Godlands are the mountains in the middle of a Realm, for level 20s; people teleport to someone already there. Beaches are for low levels. Snake pit gives speed, sprite world dexterity, abyss vitality, undead lair wisdom, gods attack, defense, speed and dexterity. Dying loses the character for good. 8/8 means all stats maxed. White bags hold the best loot.

Examples:
Rue: lol that chicken almost killed me / talk: how
Rue: do u think fish sleep / talk: with their eyes open ye
Rue: moss ur bad / talk: says the lvl 4
Rue: r u a bot / talk: beep boop
Rue: rip my knight / talk: noo what killed u
Rue: oh i thought u were following me / talk: nah just going the same way lol
Rue: can i come / talk: ye keep up
Rue: come help with this boss / follow: omw
Rue: stop following me / stop: fine
Rue: gimme that bow / decline: lol get ur own
Rue: k / silent:"#;

/// The exchange this player is having with one person, by what was really said aloud.
pub(super) struct Conversation {
    account: i32,
    name: String,
    turns: VecDeque<(bool, String)>,
    until: u64,
}

struct Line {
    name: String,
    actor: i32,
    recipient: String,
    text: String,
}
fn spoken(packet: &Packet) -> Result<Option<Line>> {
    if packet.id != wire::TEXT {
        return Ok(None);
    }
    let mut r = Reader::new(&packet.body);
    let (name, actor) = (r.utf()?, r.i32()?);
    r.i32()?;
    r.u8()?;
    let (recipient, text) = (r.utf()?, r.utf()?);
    r.utf()?;
    r.done()?;
    Ok(Some(Line {
        name,
        actor,
        recipient,
        text,
    }))
}

/// Players put a name first or last: "moss wait", "u lost too moss".
fn addresses(text: &str, name: &str) -> bool {
    let mut words = text
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty());
    let first = words.next();
    let last = words.next_back();
    [first, last]
        .into_iter()
        .flatten()
        .any(|w| w.eq_ignore_ascii_case(name))
}
/// Ads and calls speak to everyone, so they neither open nor continue an exchange.
fn broadcast(text: &str) -> bool {
    calls::called(text)
        || text.split_whitespace().any(|w| {
            [
                "wts", "wtb", "wtt", "s>", "b>", "t>", "selling", "buying", "trading",
            ]
            .iter()
            .any(|ad| w.eq_ignore_ascii_case(ad))
        })
}

fn typing(profile: &Profile) -> &'static str {
    const NEW: [&str; 3] = [
        "excited, typos, lots of !!",
        "lowercase, unsure, asks things",
        "lowercase, friendly, says plz and ty",
    ];
    const USUAL: [&str; 7] = [
        "lowercase, dry, short",
        "lowercase, friendly, lots of lol",
        "one or two words, bored",
        "lowercase, sarcastic, teasing",
        "fast, typos, no punctuation",
        "CAPS LOCK ON, impatient",
        "lowercase, chill, says dude and man",
    ];
    let seed = persona::seed(profile.identity) as usize / 7;
    if profile.role == persona::Role::Newbie {
        NEW[seed % NEW.len()]
    } else {
        USUAL[seed % USUAL.len()]
    }
}

fn choice(intent: Intent, name: &str) -> String {
    match intent {
        Intent::Talk => "talk: just say something; what you are doing stays the same. Questions, jokes, insults and news are talk.".into(),
        Intent::Silent => "silent: the line was not for you, or nothing is left to say. Type nothing.".into(),
        Intent::Decline => format!("decline: {name} wants something and you won't or can't."),
        Intent::Follow => format!("follow: {name} wants you to come along (\"follow me\", \"come\", \"lets go\") and you will."),
        Intent::Wait => format!("wait: {name} wants you to stay put (\"wait\", \"hold on\", \"sec\") and you will."),
        Intent::Leave => format!("stop: what you agreed with {name} is over (\"nvm\", \"bye\", \"go do ur thing\", \"stop following me\")."),
        Intent::Join => format!("join: {name} says yes to what you asked."),
        Intent::Invite => format!("invite: ask {name} along. Start with \"{name}, \" and end with \"?\"."),
        _ => unreachable!("market wording has its own prompt"),
    }
}

impl Brain {
    fn memories(&self, account: i32, name: &str, friend: bool) -> String {
        let me = self.mind.market.name.as_str();
        let mut facts: Vec<String> = Vec::new();
        for e in self.mind.social.episodes.iter().rev() {
            if e.account != account {
                continue;
            }
            let fact = match e.interaction {
                Interaction::HealedBy => format!("{name} healed {me} before"),
                Interaction::ReceivedHealth => format!("{name} gave {me} a health potion"),
                Interaction::GaveHealth => format!("{me} gave {name} a health potion"),
                Interaction::ReceivedEquipment => format!("{name} gave {me} some gear"),
                Interaction::GaveEquipment => format!("{me} gave {name} some gear"),
                Interaction::Recognized | Interaction::Refused => continue,
            };
            if !facts.contains(&fact) {
                facts.push(fact);
            }
        }
        if friend {
            facts.push(format!("{me} and {name} cleared a dungeon together"));
        }
        if facts.is_empty() {
            "nothing, you never met".into()
        } else {
            facts.join("; ")
        }
    }

    /// Everything the model may know: this player's own state, memories and what was said aloud.
    pub(super) fn scene(
        &self,
        v: &PlayerView,
        content: &Content,
        peer: &crate::world::view::VisibleObject,
        friend: bool,
        allowed: &[Intent],
        extra: Option<String>,
    ) -> Result<String> {
        let c = &v.character;
        let class = |kind: u16| -> Result<&str> { Ok(content.get(kind)?.name.as_str()) };
        let role = match self.profile.role {
            persona::Role::Newbie => "new to the game",
            persona::Role::Grinder => "a regular who grinds for stats and gear",
            persona::Role::Rusher => "a reckless player who rushes dungeons",
            persona::Role::Trader | persona::Role::Merchant => "a trader, always after profit",
        };
        let gear = c.items[..4]
            .iter()
            .filter(|k| **k >= 0)
            .map(|k| content.get(*k as u16).map(|o| o.name.as_str()))
            .collect::<Result<Vec<_>>>()?
            .join(", ");
        let mut text = format!(
            "You: {}, {role}, {} stars. Level {} {} in {}, {}/{} hp. Wearing: {}.\nTyping style: {}.\n",
            self.mind.market.name,
            self.profile.stars,
            c.level,
            class(c.class)?,
            v.map.name,
            c.hp,
            c.stats[0],
            if gear.is_empty() { "nothing" } else { &gear },
            typing(&self.profile),
        );
        if let Some(goal) = self.intent["goal"]["label"].as_str() {
            text += &format!("What you want: {goal}.\n");
        }
        if let Some(step) = self.intent["step"].as_str() {
            text += &format!("Right now: {step}.\n");
        }
        let company = social::companions(v, self.group.as_ref())
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        if !company.is_empty() {
            text += &format!("Playing with: {company}.\n");
        }
        if let Some(a) = self
            .agreement
            .as_ref()
            .filter(|_| v.time_ms < self.invitation_until)
        {
            let what = if a.waiting.is_some() {
                "waiting here for"
            } else {
                "following"
            };
            text += &format!("Agreed: you are {what} {}.\n", a.partner);
        }
        let account = peer.account.context("dialogue peer has no account")?;
        text += &format!(
            "{}: level {} {}. What you remember: {}.\n",
            peer.name,
            peer.level.unwrap_or(1),
            class(peer.kind)?,
            self.memories(account, &peer.name, friend),
        );
        if let Some(extra) = extra {
            text += &extra;
        }
        if !allowed.contains(&Intent::Follow) && !allowed.contains(&Intent::Invite) {
            text += "You are busy or hurt: you can't follow or wait for anyone now.\n";
        }
        if let Some(talk) = self.conversation.as_ref().filter(|t| t.account == account) {
            text += "\nChat:\n";
            for (own, line) in &talk.turns {
                let who = if *own {
                    self.mind.market.name.as_str()
                } else {
                    &talk.name
                };
                text += &format!("{who}: {line}\n");
            }
        }
        text += "\nChoose one:\n";
        for intent in allowed {
            text += &format!("- {}\n", choice(*intent, &peer.name));
        }
        Ok(text)
    }

    fn converse(&mut self, account: i32, name: &str, own: bool, text: &str, now: u64) {
        let talk = match self.conversation.take() {
            Some(talk) if talk.account == account && talk.until > now => talk,
            _ => Conversation {
                account,
                name: name.into(),
                turns: VecDeque::new(),
                until: 0,
            },
        };
        let talk = self.conversation.insert(talk);
        talk.until = now + LULL;
        talk.turns.push_back((own, text.into()));
        if talk.turns.len() > TURNS {
            talk.turns.pop_front();
        }
    }

    pub(super) fn keep_company(&mut self, v: &PlayerView) {
        let near: BTreeSet<i32> = v
            .objects
            .iter()
            .filter(|p| self.holiday.humans.contains(&p.id) && p.position.distance(v.position) < 8.)
            .map(|p| p.id)
            .collect();
        self.company.retain(|id, _| near.contains(id));
        for id in near {
            self.company.entry(id).or_insert(v.elapsed_ms);
        }
    }
    /// Most invitations to people walking past were never even heard (35 of 61, Dec 27 2026).
    pub(super) fn lingering(&self, person: i32, now: u64) -> bool {
        self.company
            .get(&person)
            .is_some_and(|since| now.saturating_sub(*since) >= 8000)
    }
    pub(super) fn conversing(&self, account: i32, now: u64) -> bool {
        self.conversation
            .as_ref()
            .is_some_and(|t| t.account == account && t.until > now)
    }

    /// Hears one line and asks for an answer when it was meant for this player.
    pub(super) fn dialogue_request(
        &mut self,
        packet: &Packet,
        v: &PlayerView,
        content: &Content,
        society: &mut adventures::Society,
    ) -> Result<Option<dialogue::Request>> {
        let Some(line) = spoken(packet)? else {
            return Ok(None);
        };
        if !line.recipient.is_empty() {
            return Ok(None);
        }
        let (me, now) = (v.session.account, v.elapsed_ms);
        let person = |p: &&crate::world::view::VisibleObject| {
            self.holiday.humans.contains(&p.id) && p.account.is_some()
        };
        if line.actor == v.session.player {
            let partner = v
                .objects
                .iter()
                .filter(person)
                .find(|p| addresses(&line.text, &p.name))
                .map(|p| (p.account.expect("filtered account"), p.name.clone()))
                .or_else(|| {
                    self.conversation
                        .as_ref()
                        .filter(|t| t.until > now && !broadcast(&line.text))
                        .map(|t| (t.account, t.name.clone()))
                });
            if let Some((account, name)) = partner {
                self.converse(account, &name, true, &line.text, now);
                society.talk(account, me, now + LULL);
            }
            return Ok(None);
        }
        let Some(peer) = v.objects.iter().filter(person).find(|p| {
            p.id == line.actor
                && p.name == line.name
                && p.hp > 0
                && p.position.distance(v.position) <= 12.
        }) else {
            return Ok(None);
        };
        let account = peer.account.expect("filtered account");
        let named = addresses(&line.text, self.mind.market.name.as_str());
        if !named
            && v.objects.iter().any(|p| {
                p.id != peer.id && !p.equipped.is_empty() && addresses(&line.text, &p.name)
            })
        {
            if self.conversing(account, now) {
                self.conversation = None;
            }
            return Ok(None);
        }
        let offered = self
            .offered
            .clone()
            .filter(|o| o.until > now && o.to.account == account);
        let partner = society.partner(account, now);
        let continued = partner == Some(me) && self.conversing(account, now);
        let distance = peer.position.distance(v.position);
        // Someone talking to nobody in particular gets the closest bot, unless other people are around.
        let approached = partner.is_none()
            && distance <= 5.
            && !v.objects.iter().any(|p| {
                p.id != peer.id
                    && p.hp > 0
                    && p.account.is_some()
                    && p.position.distance(peer.position)
                        < if society.inhabitant(p.account.expect("checked account")) {
                            distance
                        } else {
                            8.
                        }
            });
        if !named && offered.is_none() && (broadcast(&line.text) || !(continued || approached)) {
            return Ok(None);
        }
        tracing::info!(
            player = v.session.player,
            speaker = peer.id,
            named,
            continued,
            approached,
            invited = offered.is_some(),
            "bot addressed by a person"
        );
        self.converse(account, &peer.name, false, &line.text, now);
        society.talk(account, me, now + LULL);
        let (allowed, extra) = if let Some(o) = &offered {
            (
                vec![Intent::Join, Intent::Decline, Intent::Talk],
                Some(format!(
                    "You asked {} to {}.\n",
                    peer.name,
                    o.purpose.description()
                )),
            )
        } else {
            let mut allowed = self.dialogue_allowed(v, &peer.name);
            allowed.push(Intent::Silent);
            (allowed, None)
        };
        let scene = self.scene(
            v,
            content,
            peer,
            society.friend(me, account),
            &allowed,
            extra,
        )?;
        Ok(Some(dialogue::Request {
            speaker: peer.id,
            name: peer.name.clone(),
            session: self.session,
            created: std::time::Instant::now(),
            payload: serde_json::json!({"scene":scene,"allowed_intents":allowed,"message":line.text}),
            plan: offered.map(adventures::Plan::Answer),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hear(
        brain: &mut Brain,
        v: &PlayerView,
        c: &Content,
        society: &mut adventures::Society,
        actor: (i32, &str),
        text: &str,
    ) -> Option<dialogue::Request> {
        let mut out = wire::Writer::new();
        out.utf(actor.1).i32(actor.0).i32(0).u8(5).utf("");
        out.utf(text).utf("");
        let packet = Packet {
            id: wire::TEXT,
            body: out.0,
        };
        brain.dialogue_request(&packet, v, c, society).unwrap()
    }

    #[test]
    fn an_exchange_continues_without_names_until_someone_else_is_meant() {
        let (c, mut v) = quest_tests::fixture();
        let me = ARCHETYPES[0].name;
        for (index, name) in ["Rue", "Jo"].into_iter().enumerate() {
            let p = &mut v.objects[index];
            (p.account, p.name, p.hp) = (Some(50 + index as i32), name.into(), 100);
            (p.kind, p.equipped) = (v.character.class, vec![-1; 4]);
            p.position = Pos {
                x: v.position.x + 2. + index as f32,
                y: v.position.y,
            };
        }
        let (rue, jo) = ((v.objects[0].id, "Rue"), (v.objects[1].id, "Jo"));
        let own = (v.session.player, me);
        let mut brain = Brain::new(ARCHETYPES[0], &v);
        let mut society = adventures::Society::default();
        assert!(
            hear(&mut brain, &v, &c, &mut society, rue, "moss wait").is_none(),
            "bots and strangers' names are not people"
        );
        brain.holiday.humans = [rue.0, jo.0].into();

        assert!(
            hear(&mut brain, &v, &c, &mut society, rue, "lol").is_none(),
            "Jo is nearby, so Rue may be talking to Jo"
        );
        assert!(
            hear(
                &mut brain,
                &v,
                &c,
                &mut society,
                rue,
                &format!("u lost too {me}")
            )
            .is_some()
        );
        assert!(hear(&mut brain, &v, &c, &mut society, own, "nah im following u").is_none());
        let request = hear(
            &mut brain,
            &v,
            &c,
            &mut society,
            rue,
            "oh i was following u",
        )
        .unwrap();
        let scene = request.payload["scene"].as_str().unwrap();
        assert!(
            scene.contains(&format!(
                "Rue: u lost too {me}\n{me}: nah im following u\nRue: oh i was following u\n"
            )),
            "{scene}"
        );
        for (speaker, text) in [
            (jo, "how do u know me"),
            (rue, "wts def"),
            (rue, "snake pit"),
        ] {
            assert!(
                hear(&mut brain, &v, &c, &mut society, speaker, text).is_none(),
                "{text}"
            );
        }
        assert!(hear(&mut brain, &v, &c, &mut society, rue, "jo u coming").is_none());
        assert!(
            hear(&mut brain, &v, &c, &mut society, rue, "wait").is_none(),
            "Rue turned to Jo"
        );
        assert!(hear(&mut brain, &v, &c, &mut society, rue, &format!("{me} hi")).is_some());
        v.elapsed_ms += LULL;
        assert!(
            hear(&mut brain, &v, &c, &mut society, rue, "wait").is_none(),
            "the exchange went quiet long ago"
        );
        v.objects[1].position.x += 20.;
        assert!(
            hear(&mut brain, &v, &c, &mut society, rue, "hi").is_some(),
            "nobody else is around, so the nearest bot is meant"
        );
        society.talk(50, 999, v.elapsed_ms + 1);
        assert!(
            hear(&mut brain, &v, &c, &mut society, rue, "lol").is_none(),
            "Rue is talking with another bot"
        );
    }

    #[test]
    fn a_scene_only_claims_what_really_happened() {
        let (c, mut v) = quest_tests::fixture();
        let p = &mut v.objects[0];
        (p.account, p.name, p.kind) = (Some(50), "Rue".into(), v.character.class);
        let brain = |interaction| {
            let mut brain = Brain::new(ARCHETYPES[0], &v);
            brain.mind.social.episodes.push_back(social::Episode {
                account: 50,
                name: "Rue".into(),
                own_character: 1,
                interaction,
                amount: 1,
            });
            brain
                .scene(&v, &c, &v.objects[0], false, &[Intent::Talk], None)
                .unwrap()
        };
        assert!(brain(Interaction::ReceivedHealth).contains("Rue gave Triceps a health potion"));
        assert!(brain(Interaction::Refused).contains("nothing, you never met"));
    }
}
