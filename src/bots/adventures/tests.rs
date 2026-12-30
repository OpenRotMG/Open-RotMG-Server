use super::*;
use crate::world::view::{PlayerMarker, VisibleObject};
use dialogue::Intent;

const RUE: i32 = 50;

/// A level 20 bot at (10, 10) with nothing left to want, and Rue two tiles away.
fn scene() -> (Content, PlayerView, Brain, Society) {
    let (c, mut v) = quest_tests::fixture();
    let own = &mut v.character;
    own.level = 20;
    let weapon = c.objects.values().find(|o| {
        o.slot_type == c.objects[&own.class].slots[0]
            && o.tier == Some(8)
            && !o.projectiles.is_empty()
    });
    own.items[0] = weapon.unwrap().kind.into();
    own.items[2] = 2656;
    own.items[4] = 0xa22;
    own.base_stats = c.classes[&own.class].caps;
    let rue = &mut v.objects[0];
    (rue.account, rue.name) = (Some(RUE), "Rue".into());
    (rue.kind, rue.level) = (own.class, Some(20));
    (rue.hp, rue.max_hp) = (600, 600);
    rue.equipped.clone_from(&own.items);
    v.quest = None;
    stand(&mut v, Pos { x: 12.5, y: 10.5 });
    // Someone who hunts quests rather than gods.
    let profile = (persona::PERSONAS.iter())
        .find(|p| quests::hunts_quests(p) && bands::suitable(20, p.identity) == 4)
        .unwrap();
    let mut brain = Brain::new(*profile, &v);
    brain.holiday.humans = [2].into();
    let mut society = Society::default();
    society.actors.insert(1);
    v.elapsed_ms += INVITE_AGAIN_MS;
    v.time_ms += 10_000;
    brain.company.insert(2, 0);
    observe(&mut brain, &v, &c);
    (c, v, brain, society)
}
/// Puts Rue somewhere.
fn stand(v: &mut PlayerView, position: Pos) {
    v.objects[0].position = position;
    v.player_markers = vec![PlayerMarker {
        id: 2,
        account: RUE,
        name: "Rue".into(),
        position,
    }];
}
fn observe(brain: &mut Brain, v: &PlayerView, c: &Content) {
    let identity = brain.profile.identity;
    (brain.crowd.bands).observe(v, c, &mut brain.mind.godlands, true, identity);
}
fn invitation(brain: &Brain, v: &PlayerView, c: &Content, society: &mut Society) -> Option<Plan> {
    society.next(brain, v, c, true).unwrap()
}
fn asked(brain: &Brain, v: &PlayerView, c: &Content, plan: Option<Plan>) -> String {
    let request = brain.adventure_request(plan.unwrap(), v, c, false).unwrap();
    let scene = facts(&request);
    let wish = scene
        .lines()
        .find(|l| l.starts_with("You want to"))
        .unwrap();
    wish.split(" and Rue is").next().unwrap().to_owned()
}
/// What the model is told before the chat itself.
fn facts(request: &dialogue::Request) -> &str {
    let messages = &request.payload["scene"]["messages"];
    messages[0]["content"].as_str().unwrap()
}
fn hear(
    brain: &mut Brain,
    v: &PlayerView,
    c: &Content,
    society: &mut Society,
    text: &str,
) -> dialogue::Request {
    let mut out = wire::Writer::new();
    out.utf("Rue").i32(2).i32(0).u8(5).utf("");
    out.utf(text).utf("");
    let packet = Packet {
        id: wire::TEXT,
        body: out.0,
    };
    let request = brain.dialogue_request(&packet, v, c, society).unwrap();
    request.unwrap_or_else(|| panic!("{text:?} was not for the bot"))
}
/// What the controller does with a line it understood by itself.
fn settle(
    brain: &mut Brain,
    v: &PlayerView,
    society: &mut Society,
    mut request: dialogue::Request,
) -> Intent {
    let mut reply = request.answer.take().expect("settled without the provider");
    let intent = reply.intent;
    dialogue::act(society, brain, &mut request, &mut reply, v).unwrap();
    brain.group = society.group(1, v.elapsed_ms);
    brain.offered = society.outgoing(1, v.elapsed_ms);
    intent
}
fn portal(v: &mut PlayerView, id: i32, kind: u16, x: f32) {
    v.objects.push(VisibleObject {
        id,
        account: None,
        kind,
        name: String::new(),
        position: Pos { x, y: 14.5 },
        hp: 0,
        max_hp: 0,
        level: None,
        equipped: vec![],
        contents: vec![],
        blocks: false,
        usable: true,
        condition_mask: None,
    });
}

#[test]
fn a_bot_asks_for_help_with_what_it_needs_now() {
    let (c, v, brain, mut society) = scene();
    assert!(
        invitation(&brain, &v, &c, &mut society).is_none(),
        "nothing to ask for"
    );

    let need = |change: &dyn Fn(&mut PlayerView, &mut Brain)| {
        let (c, mut v, mut brain, mut society) = scene();
        change(&mut v, &mut brain);
        observe(&mut brain, &v, &c);
        let plan = invitation(&brain, &v, &c, &mut society);
        asked(&brain, &v, &c, plan)
    };
    let missing =
        |stat: usize| move |v: &mut PlayerView, _: &mut Brain| v.character.base_stats[stat] = 10;
    let speed = need(&missing(4));
    assert!(
        speed.contains("do Snake Pit") && speed.contains("Potion of Speed"),
        "{speed}"
    );
    let dexterity = need(&missing(5));
    assert!(dexterity.contains("do Sprite World"), "{dexterity}");
    let gear = need(&|v, _| v.character.items[2] = -1);
    assert!(gear.contains("better gear"), "{gear}");
    let level = need(&|v, _| {
        v.character.level = 12;
        v.objects[0].level = Some(9);
    });
    assert!(level.contains("level up"), "{level}");
    let gods = need(&|_, brain| {
        let farmer = (persona::PERSONAS.iter())
            .find(|p| !quests::hunts_quests(p) && bands::suitable(20, p.identity) == 4);
        brain.profile = *farmer.unwrap();
    });
    assert!(gods.contains("farm gods"), "{gods}");

    let (c, mut v, brain, mut society) = scene();
    v.character.base_stats[4] = 10;
    v.objects[0].level = Some(3);
    assert!(
        invitation(&brain, &v, &c, &mut society).is_none(),
        "a level 3 would only die there"
    );
}

#[test]
fn a_potion_that_pays_for_the_wanted_item_is_the_reason_to_go() {
    let (c, mut v, mut brain, mut society) = scene();
    v.character.base_stats[4] = 10;
    let target = (c.item_values.kinds()).find(|kind| {
        c.item_values.quote_range(*kind).is_ok()
            && pursuits::market::acquisition::helps_target(&c, *kind, 0xa4c)
            && !pursuits::market::acquisition::helps_target(&c, *kind, 0xa21)
    });
    let Some(target) = target else {
        panic!("no item is paid for with Dexterity but not Speed");
    };
    brain.mind.intentions = Some(
        serde_json::from_value(
            serde_json::json!({"next_id":2,"transition":"","main":{"id":1,"character":1,
            "objective":{"item":{"reason":"upgrade","revision":0}},"target":target}}),
        )
        .unwrap(),
    );
    brain.mind.market.set_target(Some(target));
    let plan = invitation(&brain, &v, &c, &mut society);
    let wish = asked(&brain, &v, &c, plan);
    let item = &c.objects[&(target as u16)].name;
    assert!(
        wish.contains("Sprite World") && wish.contains(&format!("pay for the {item}")),
        "{wish}"
    );
}

#[test]
fn a_yes_changes_where_the_bot_goes_and_a_no_does_not() {
    // What Rue answers, and which portal the bot then walks to.
    let go = |line: Option<&str>| {
        let (c, mut v, mut brain, mut society) = scene();
        for stat in [5, 6, 7] {
            v.character.base_stats[stat] = 10;
        }
        let plan = invitation(&brain, &v, &c, &mut society).unwrap();
        society.apply(member(1), plan, false, v.elapsed_ms);
        brain.offered = society.outgoing(1, v.elapsed_ms);
        let intent = line.map(|line| {
            let request = hear(&mut brain, &v, &c, &mut society, line);
            settle(&mut brain, &v, &mut society, request)
        });
        // The outing was for an Abyss, and the Undead Lair is closer.
        portal(&mut v, 7, 0x71a, 10.5);
        portal(&mut v, 8, 0x71b, 14.5);
        portal(&mut v, 9, 0x70c, 18.5);
        if line.is_none() {
            brain.offered = None;
        }
        (
            intent,
            quest_tests::adventure(&mut brain, &v, &c).goal,
            society,
        )
    };
    let (_, unasked, _) = go(None);
    assert_eq!(go(Some("ok go")).0, Some(Intent::Join));
    assert_eq!(unasked, Goal::Portal(7));
    let (intent, goal, _) = go(Some("k"));
    assert_eq!((intent, goal), (Some(Intent::Join), Goal::Portal(8)));
    let (intent, goal, _) = go(Some("nah lets do sprite"));
    assert_eq!((intent, goal), (Some(Intent::Join), Goal::Portal(9)));
    let (intent, goal, society) = go(Some("nah"));
    assert_eq!((intent, goal), (Some(Intent::Decline), unasked));
    assert!(society.trips.is_empty() && society.offers.is_empty());
    assert!(
        society.cooldown[&RUE] > INVITE_AGAIN_MS + 60_000,
        "the next bot leaves Rue alone"
    );
}

#[test]
fn whoever_asks_why_is_told_the_reason_and_can_still_say_yes_later() {
    let (c, mut v, mut brain, mut society) = scene();
    v.character.base_stats[4] = 10;
    let plan = invitation(&brain, &v, &c, &mut society).unwrap();
    society.apply(member(1), plan, false, v.elapsed_ms);
    brain.offered = society.outgoing(1, v.elapsed_ms);
    v.elapsed_ms += 50_000;
    let why = hear(&mut brain, &v, &c, &mut society, "why");
    assert!(why.answer.is_none(), "the provider words it");
    let scene = facts(&why);
    assert!(
        scene.contains("You asked Rue to do Snake Pit together, because its Potion of Speed"),
        "{scene}"
    );
    v.elapsed_ms += 50_000;
    brain.offered = society.outgoing(1, v.elapsed_ms);
    let yes = hear(&mut brain, &v, &c, &mut society, "ok lets go");
    assert_eq!(settle(&mut brain, &v, &mut society, yes), Intent::Join);
    let how = hear(&mut brain, &v, &c, &mut society, "how come u need it");
    let scene = facts(&how);
    assert!(
        scene.contains("Agreed: you and Rue do Snake Pit"),
        "{scene}"
    );
    let go = hear(&mut brain, &v, &c, &mut society, "ok go");
    assert_eq!(settle(&mut brain, &v, &mut society, go), Intent::Talk);
    v.elapsed_ms += 60_000;
    assert_eq!(
        (society.partner(RUE, v.elapsed_ms), society.host(RUE)),
        (None, Some(1))
    );
    let moved = hear(&mut brain, &v, &c, &mut society, "wanna do gods instead");
    settle(&mut brain, &v, &mut society, moved);
    assert_eq!(brain.group.unwrap().purpose, Purpose::Godlands);
}

#[test]
fn a_yes_on_an_old_outing_gets_the_full_wait_and_a_bye_at_the_door_ends_it() {
    let (c, mut v, mut brain, mut society) = scene();
    society.actors.insert(9);
    let offer = |account| {
        Plan::Answer(Offer {
            from: member(1),
            to: member(account),
            purpose: Purpose::Equipment,
            until: u64::MAX,
            answer_started: false,
        })
    };
    society.apply(member(1), offer(9), true, v.elapsed_ms);
    v.elapsed_ms += 599_000;
    society.apply(member(1), offer(RUE), true, v.elapsed_ms);
    v.elapsed_ms += 110_000;
    brain.group = society.group(1, v.elapsed_ms);
    assert_eq!(brain.guest(), Some(RUE));
    brain.portal = Some((7, v.time_ms + 5000));
    brain.calls.guest = Some(2);
    let bye = hear(&mut brain, &v, &c, &mut society, "bye");
    assert_eq!(settle(&mut brain, &v, &mut society, bye), Intent::Leave);
    assert!(!brain.holding_door() && society.group(RUE, v.elapsed_ms).is_none());
}

#[test]
fn whoever_asks_to_come_along_is_taken_along() {
    for line in [
        "can i come",
        "can i follow u?",
        "wanna play together",
        "yo can i come with u pls",
        "can u help me lvl up",
    ] {
        let (c, mut v, mut brain, mut society) = scene();
        v.character.base_stats[4] = 10;
        let line = &format!("{} {line}", brain.profile.name);
        let request = hear(&mut brain, &v, &c, &mut society, line);
        assert_eq!(
            settle(&mut brain, &v, &mut society, request),
            Intent::Join,
            "{line}"
        );
        assert_eq!(brain.guest(), Some(RUE), "{line}");
        assert_eq!(brain.seeking(&v), Some(0x718), "its own plan stands");
        stand(&mut v, Pos { x: 40.5, y: 10.5 });
        v.map.allow_teleport = false;
        let goal = quest_tests::adventure(&mut brain, &v, &c).goal;
        assert_eq!(goal, Goal::Follow(2), "a yes is meant: {line}");
        v.objects[0].position.x = 12.5;
        let again = hear(&mut brain, &v, &c, &mut society, line);
        assert_eq!(settle(&mut brain, &v, &mut society, again), Intent::Talk);
    }

    // A party of bots takes a person in as well.
    let (c, v, mut brain, mut society) = scene();
    society.actors.insert(9);
    let party = Offer {
        from: member(1),
        to: member(9),
        purpose: Purpose::Equipment,
        until: u64::MAX,
        answer_started: false,
    };
    society.apply(member(1), Plan::Answer(party), true, v.elapsed_ms);
    brain.group = society.group(1, v.elapsed_ms);
    let line = format!("{} can i come", brain.profile.name);
    let request = hear(&mut brain, &v, &c, &mut society, &line);
    assert_eq!(settle(&mut brain, &v, &mut society, request), Intent::Join);
    assert_eq!(brain.group.unwrap().members.len(), 3);
}

#[test]
fn whoever_may_not_come_along_is_told_the_true_reason() {
    type Change = fn(&mut PlayerView, &mut Brain, &mut Society);
    let cases: [(Change, &str); 4] = [
        (
            |v, _, _| v.objects[0].level = Some(3),
            "because Rue is not strong enough for that: you want to farm gods",
        ),
        (
            |v, _, _| v.objects[0].hp = 100,
            "because Rue is hurt: you want to farm gods",
        ),
        (
            |_, brain, _| brain.profile.seated = true,
            "because you are trading here",
        ),
        (
            |v, brain, society| {
                let offer = Offer {
                    from: member(1),
                    to: Member {
                        account: 60,
                        name: "Jo".into(),
                    },
                    purpose: Purpose::Godlands,
                    until: u64::MAX,
                    answer_started: false,
                };
                society.apply(member(1), Plan::Answer(offer), true, v.elapsed_ms);
                brain.group = society.group(1, v.elapsed_ms);
            },
            "because you are playing with Jo",
        ),
    ];
    for (change, why) in cases {
        let (c, mut v, mut brain, mut society) = scene();
        change(&mut v, &mut brain, &mut society);
        let line = format!("{} can i come", brain.profile.name);
        let request = hear(&mut brain, &v, &c, &mut society, &line);
        assert!(request.answer.is_none(), "the provider words it: {why}");
        assert_eq!(
            request.payload["allowed_intents"],
            serde_json::json!(["talk", "decline"]),
            "{why}"
        );
        let told = facts(&request);
        assert!(told.contains("You won't, because"), "{told}");
        assert!(told.contains(why), "{told}");
        assert!(society.host(RUE).is_none() && society.offers.is_empty());
    }
}

/// Rue asks everyone; what each bot then does by itself, looking every tenth of a second. Jo stands beside her.
fn everyone_hears(
    text: &str,
    jo: Option<&str>,
    bots: &mut [(Content, PlayerView, Brain)],
) -> Vec<Option<(u64, dialogue::Request)>> {
    let mut society = Society::default();
    society.actors.extend([1, 9]);
    let mut lines = vec![(0, 2, "Rue", text)];
    lines.extend(jo.map(|line| (2000, 3, "Jo", line)));
    let mut taken: Vec<_> = bots.iter().map(|_| None).collect();
    for ms in (0..12_000).step_by(100) {
        for (n, (c, v, brain)) in bots.iter_mut().enumerate() {
            for (_, id, name, line) in lines.iter().filter(|(at, ..)| *at == ms) {
                let mut out = wire::Writer::new();
                out.utf(name).i32(*id).i32(0).u8(5).utf("");
                out.utf(line).utf("");
                let packet = Packet {
                    id: wire::TEXT,
                    body: out.0,
                };
                let at_once = brain.dialogue_request(&packet, v, c, &mut society);
                assert!(at_once.unwrap().is_none(), "{line}");
            }
            v.elapsed_ms += 100;
            if let Some(request) = brain.answer_everyone(v, c, &mut society).unwrap() {
                taken[n] = Some((ms, request));
            }
        }
    }
    taken
}
/// A bot `away` tiles east of Rue, who has Jo beside her or not.
fn onlooker(account: i32, away: f32, jo: bool) -> (Content, PlayerView, Brain) {
    let (c, mut v, mut brain, _) = scene();
    (v.session.account, v.session.player) = (account, 100 + account);
    brain.mind.account = account;
    brain.mind.market.name = format!("Bot{account}");
    let rue = v.objects[0].position;
    v.position = Pos {
        x: rue.x + away,
        y: rue.y,
    };
    if jo {
        let mut o = quest_tests::fixture().1.objects.remove(0);
        (o.id, o.account, o.name) = (3, Some(60), "Jo".into());
        o.position = Pos {
            x: rue.x - 1.,
            y: rue.y,
        };
        v.objects.push(o);
        brain.holiday.humans.insert(3);
    }
    (c, v, brain)
}

#[test]
fn a_question_to_everyone_gets_one_answer_from_the_nearest_unless_a_person_gives_it() {
    let bots = |jo| [onlooker(1, 7., jo), onlooker(9, 3., jo)];
    for question in ["im new, what do i do", "anyone know how to get def?"] {
        let taken = everyone_hears(question, None, &mut bots(false));
        assert!(taken[0].is_none(), "{question}");
        let (at, request) = taken[1].as_ref().expect(question);
        assert!(*at < 1000 && request.answer.is_none(), "{question}");

        let taken = everyone_hears(question, None, &mut bots(true));
        assert!(taken[0].is_none(), "{question}");
        let (at, _) = taken[1].as_ref().expect("Jo says nothing");
        assert!(*at >= 5000, "Jo gets time to answer: {at}");

        let taken = everyone_hears(question, Some("click a portal"), &mut bots(true));
        assert!(taken.iter().all(Option::is_none), "Jo answered");
    }
    for talk in ["did u do the homework", "wanna play together", "u coming?"] {
        let taken = everyone_hears(talk, None, &mut bots(true));
        assert!(taken.iter().all(Option::is_none), "Rue meant Jo: {talk}");
    }
}

#[test]
fn a_request_to_everyone_goes_to_someone_who_can_say_yes() {
    let trader = |account, away| {
        let mut bot = onlooker(account, away, false);
        bot.2.profile.seated = true;
        bot
    };
    let line = "any1 wanna play together";
    let mut bots = [trader(1, 1.), onlooker(9, 6., false)];
    let mut taken = everyone_hears(line, None, &mut bots);
    assert!(taken[0].is_none(), "the trader leaves it to others");
    let (_, request) = taken[1].take().expect("someone comes along");
    assert_eq!(request.answer.unwrap().intent, Intent::Join);

    let mut taken = everyone_hears(line, None, &mut [trader(1, 1.)]);
    let (_, request) = taken[0].take().expect("nobody can, so one says so");
    assert!(facts(&request).contains("because you are trading here"));
}

#[test]
fn another_plan_is_refused_for_the_reason_it_fails() {
    for (hurt, level, why) in [
        (true, 20, "because Rue is hurt"),
        (false, 5, "because Rue is not strong enough for that"),
    ] {
        let (c, mut v, mut brain, mut society) = scene();
        v.character.level = 12;
        v.objects[0].level = Some(5);
        let plan = invitation(&brain, &v, &c, &mut society).unwrap();
        society.apply(member(1), plan, false, v.elapsed_ms);
        brain.offered = society.outgoing(1, v.elapsed_ms);
        v.character.level = 20;
        v.objects[0].level = Some(level);
        if hurt {
            v.objects[0].hp = 100;
        }
        let request = hear(&mut brain, &v, &c, &mut society, "nah lets do gods");
        assert!(request.answer.is_none());
        assert!(facts(&request).contains(why), "{}", facts(&request));
    }
}

#[test]
fn partners_walk_to_the_portal_together() {
    let (c, mut v, mut brain) = out_with_rue();
    enter(&mut v, &mut brain, NEXUS, "nexus");
    portal(&mut v, 7, 0x712, 11.5);
    v.objects.last_mut().unwrap().name = "NexusPortal.Djinn (60/85)".into();
    brain.nexus_until = u64::MAX;
    assert!(brain.escort(&v).is_none());
    v.position = Pos { x: 25.5, y: 14.5 };
    for (behind, goal) in [
        (3., Goal::Portal(7)),
        (10., Goal::Gather(1)),
        (7., Goal::Gather(1)),
        (5., Goal::Portal(7)),
        // Whoever is ahead is not waited for.
        (-13., Goal::Follow(2)),
    ] {
        let x = v.position.x + behind;
        stand(&mut v, Pos { x, y: 14.5 });
        let d = decide(&mut brain, &mut v, &c);
        assert_eq!((behind, &d.goal), (behind, &goal));
        brain.goal = d.goal;
    }
    v.position = Pos { x: 11.5, y: 14.5 };
    stand(&mut v, Pos { x: 25.5, y: 14.5 });
    assert!(
        decide(&mut brain, &mut v, &c).journey.is_none(),
        "holds the door"
    );
    stand(&mut v, Pos { x: 13.5, y: 14.5 });
    brain.meet_guest(&v);
    let entering = decide(&mut brain, &mut v, &c);
    assert!(matches!(entering.journey, Some(Journey::Portal(7))));
}

#[test]
fn partners_stay_together_and_the_outing_ends() {
    let (c, mut v, mut brain, mut society) = scene();
    let offer = Offer {
        from: member(1),
        to: member(RUE),
        purpose: Purpose::Run {
            portal: 0x718,
            item: None,
        },
        until: v.elapsed_ms + 60_000,
        answer_started: false,
    };
    society.apply(member(1), Plan::Answer(offer), true, v.elapsed_ms);
    brain.group = society.group(1, v.elapsed_ms);
    assert_eq!(brain.seeking(&v), Some(0x718));

    // Rue is fifteen tiles behind when the portal is reached, then catches up.
    v.map.allow_teleport = false;
    v.position = Pos { x: 40.5, y: 14.5 };
    stand(&mut v, Pos { x: 30.5, y: 14.5 });
    portal(&mut v, 7, 0x718, 40.5);
    let waiting = quest_tests::adventure(&mut brain, &v, &c);
    assert_eq!(waiting.goal, Goal::Portal(7));
    assert!(waiting.journey.is_none() && waiting.chat.is_some());
    stand(&mut v, Pos { x: 39.5, y: 14.5 });
    brain.meet_guest(&v);
    let entering = quest_tests::adventure(&mut brain, &v, &c);
    assert!(matches!(entering.journey, Some(Journey::Portal(7))));

    v.objects.pop();
    stand(&mut v, Pos { x: 20.5, y: 14.5 });
    assert_eq!(
        quest_tests::adventure(&mut brain, &v, &c).goal,
        Goal::Follow(2)
    );
    v.player_markers.clear();
    assert!(
        matches!(
            quest_tests::adventure(&mut brain, &v, &c).goal,
            Goal::Gather(_)
        ),
        "waits for a partner still on the way in"
    );

    assert_eq!(brain.parting(&v, 2), RUE, "a bye ends it for every bot");

    let before = (20, v.character.clears);
    assert!(!brain.group.as_ref().unwrap().met(&v, &before));
    v.character.clears[1] += 1;
    assert!(brain.group.as_ref().unwrap().met(&v, &before));
    society.completed(1, &v, &before);
    brain.group = society.group(1, v.elapsed_ms);
    assert!(brain.guest().is_none(), "the goal is met");
    society.leave(1);
    assert!(society.trips.is_empty(), "Rue alone is not an outing");
}

fn out_with_rue() -> (Content, PlayerView, Brain) {
    let (c, v, mut brain, mut society) = scene();
    let offer = Offer {
        from: member(1),
        to: member(RUE),
        purpose: Purpose::Equipment,
        until: v.elapsed_ms + 60_000,
        answer_started: false,
    };
    society.apply(member(1), Plan::Answer(offer), true, v.elapsed_ms);
    brain.group = society.group(1, v.elapsed_ms);
    brain.nexus_until = 0;
    (c, v, brain)
}
const NEXUS: i32 = -2;
fn decide(brain: &mut Brain, v: &mut PlayerView, c: &Content) -> Decision {
    v.tick += 5;
    v.time_ms += 250;
    brain.decide(v, c).unwrap()
}
fn enter(v: &mut PlayerView, brain: &mut Brain, world: i32, template: &str) {
    v.session.world = world;
    brain.session.0 = world;
    v.map.template = Some(template.into());
}

#[test]
fn a_trade_or_a_vault_visit_is_waited_for_two_minutes_with_one_word() {
    for gone in [false, true] {
        let (c, mut v, mut brain) = out_with_rue();
        enter(&mut v, &mut brain, NEXUS, "nexus");
        portal(&mut v, 7, 0x712, 11.5);
        v.objects[1].name = "Medusa (3/85)".into();
        v.position = Pos { x: 11.5, y: 18.5 };
        stand(&mut v, Pos { x: 12.5, y: 25.5 });
        if gone {
            v.objects.remove(0);
            v.player_markers.clear();
        }
        assert!(brain.escort(&v).is_none());
        for n in 1..=11 {
            v.elapsed_ms += 10_000;
            let word = brain.escort(&v);
            if n == 1 {
                assert!(word.unwrap().lines.contains(&"k ill wait"));
            } else {
                assert!(word.is_none(), "said it once");
            }
            let d = decide(&mut brain, &mut v, &c);
            assert!(d.journey.is_none() && d.movement.is_none(), "{:?}", d.goal);
        }
        v.elapsed_ms += 11_000;
        brain.group.as_mut().unwrap().host = 9;
        assert!(brain.escort(&v).is_none(), "one bot speaks");
        brain.group.as_mut().unwrap().host = 1;
        assert_eq!(brain.escort(&v).unwrap().over, Some("person_elsewhere"));
    }
}

#[test]
fn private_trading_and_unseen_world_changes_make_no_difference_to_the_escort() {
    let (c, _, brain) = out_with_rue();
    let c = Arc::new(c);
    let mut d =
        crate::world::Directory::test_with_seed(std::path::Path::new("data"), c.clone(), 8, 7)
            .unwrap();
    let (packets, _receiver) = tokio::sync::mpsc::channel(1024);
    let (lost, _) = tokio::sync::watch::channel(None);
    let mut join = |account, name: &str| {
        let mut ch =
            crate::store::Character::fresh(c.get(crate::content::WIZARD).unwrap()).unwrap();
        (ch.account, ch.id, ch.name) = (account, account, name.into());
        let output = (account == 1).then(|| crate::world::Output {
            packets: packets.clone(),
            lost: lost.clone(),
        });
        d.worlds.get_mut(&NEXUS).unwrap().enter(ch, output).unwrap()
    };
    let (me, rue, jo) = (join(1, "Moss"), join(RUE, "Rue"), join(60, "Jo"));
    d.worlds.get_mut(&NEXUS).unwrap().updates(me, true).unwrap();
    let observe = |d: &crate::world::Directory| {
        let mut v = d.player_view(me).unwrap();
        let mut b = Brain::new(ARCHETYPES[0], &v);
        b.group = brain.group.clone();
        assert!(b.escort(&v).is_none());
        v.elapsed_ms += 4000;
        let words = b.escort(&v).map(|w| w.lines);
        let action = decide(&mut b, &mut v, &c);
        (
            words,
            action.goal,
            action.movement.map(tile),
            action.journey.is_some(),
        )
    };
    let beside = observe(&d);
    let w = d.worlds.get_mut(&NEXUS).unwrap();
    w.request_trade(rue, "Jo".into()).unwrap();
    w.request_trade(jo, "Rue".into()).unwrap();
    assert!(w.has_active_trade(rue));
    assert_eq!(observe(&d), beside);
    let ch = d.worlds.get_mut(&NEXUS).unwrap().leave(rue).unwrap();
    let away = observe(&d);
    let vault = d.instance("vault", Some(RUE), None).unwrap();
    for world in [vault, -3, 1] {
        let player = d
            .worlds
            .get_mut(&world)
            .unwrap()
            .enter(ch.clone(), None)
            .unwrap();
        assert_eq!(observe(&d), away);
        d.worlds.get_mut(&world).unwrap().leave(player).unwrap();
    }
}

#[test]
fn only_a_witnessed_entry_picks_a_door_for_a_missing_partner() {
    use crate::world::view::ObservedDungeonEntry;
    for (world, template, kind) in [(NEXUS, "nexus", 0x712), (1, "realm", 0x71b)] {
        let (c, mut v, mut brain) = out_with_rue();
        enter(&mut v, &mut brain, world, template);
        assert!(brain.escort(&v).is_none());
        for id in [7, 8] {
            portal(&mut v, id, kind, 11.5 + (id - 7) as f32 * 3.);
            v.objects.last_mut().unwrap().name = "Medusa (3/85)".into();
        }
        v.objects.remove(0);
        v.player_markers.clear();
        v.dungeon_entries.push(ObservedDungeonEntry {
            source_world: world,
            sequence: 2,
            entrant: 2,
            account: 99,
            name: "Other".into(),
            portal: 8,
            portal_kind: kind,
            observed_ms: v.elapsed_ms,
            expires_ms: v.elapsed_ms + 10_000,
        });
        assert!(brain.escort(&v).is_none());
        let unknown = decide(&mut brain, &mut v, &c);
        assert!(matches!(unknown.goal, Goal::Gather(_)) && unknown.journey.is_none());
        let e = &mut v.dungeon_entries[0];
        (e.account, e.name) = (RUE, "Rue".into());
        assert_eq!(decide(&mut brain, &mut v, &c).goal, Goal::Portal(8));
        v.position = Pos { x: 14.5, y: 14.5 };
        let near = decide(&mut brain, &mut v, &c);
        assert!(
            matches!(near.journey, Some(Journey::Portal(8))),
            "{:?}",
            near.journey
        );
        let (hp, max) = (v.character.hp, v.character.stats[0]);
        v.character.hp = max * 7 / 10;
        let hurt = decide(&mut brain, &mut v, &c);
        assert!(
            hurt.journey.is_none(),
            "heals before it follows: {:?}",
            hurt.goal
        );
        v.character.hp = hp;
        v.elapsed_ms += 11_000;
        let expired = decide(&mut brain, &mut v, &c);
        assert!(matches!(expired.goal, Goal::Gather(_)) && expired.journey.is_none());
    }
}

#[test]
fn a_yes_counts_from_someone_already_through_the_door() {
    use crate::world::view::ObservedDungeonEntry;
    let (c, mut v, mut brain, mut society) = scene();
    v.character.base_stats[5] = 10;
    let plan = invitation(&brain, &v, &c, &mut society).unwrap();
    society.apply(member(1), plan, false, v.elapsed_ms);
    brain.offered = society.outgoing(1, v.elapsed_ms);
    enter(&mut v, &mut brain, NEXUS, "nexus");
    let mut request = hear(&mut brain, &v, &c, &mut society, "aight bet");
    portal(&mut v, 8, 0x712, 12.5);
    v.objects.last_mut().unwrap().name = "Medusa (3/85)".into();
    v.dungeon_entries.push(ObservedDungeonEntry {
        source_world: NEXUS,
        sequence: 2,
        entrant: 2,
        account: RUE,
        name: "Rue".into(),
        portal: 8,
        portal_kind: 0x712,
        observed_ms: v.elapsed_ms,
        expires_ms: v.elapsed_ms + 10_000,
    });
    v.objects.remove(0);
    v.player_markers.clear();
    v.elapsed_ms += 2000;
    // The bot's own bags were being saved just then.
    v.lifecycle.busy = true;
    let mut yes = dialogue::Reply {
        intent: Intent::Join,
        reply: "k".into(),
    };
    dialogue::act(&mut society, &mut brain, &mut request, &mut yes, &v).unwrap();
    v.lifecycle.busy = false;
    brain.group = society.group(1, v.elapsed_ms);
    brain.nexus_until = 0;
    brain.escort(&v);
    assert_eq!(decide(&mut brain, &mut v, &c).goal, Goal::Portal(8));
}

#[test]
fn an_outing_keeps_to_ground_the_weaker_partner_survives_and_ends_with_their_death() {
    let (c, mut v, mut brain) = out_with_rue();
    v.session.world = 1;
    let mut god = quest_tests::fixture().1.objects.remove(0);
    let kind = |tier| {
        c.objects
            .values()
            .find(|o| o.enemy && bands::tier(o.terrain) == tier)
    };
    (god.id, god.kind) = (30, kind(4).unwrap().kind);
    god.position = Pos { x: 60.5, y: 10.5 };
    v.objects.push(god);
    for (level, limit) in [(20, 4), (12, 2), (3, 0)] {
        v.objects[0].level = Some(level);
        assert!(brain.escort(&v).is_none());
        observe(&mut brain, &v, &c);
        assert_eq!(brain.crowd.bands.limit, limit);
        let goal = quest_tests::adventure(&mut brain, &v, &c).goal;
        let climbs = matches!(goal, Goal::Venture | Goal::Hunt(30));
        assert_eq!(climbs, level == 20, "{goal:?}");
    }
    v.objects[0].hp = 0;
    let word = brain.escort(&v).unwrap();
    assert_eq!((word.over, word.lines[0]), (Some("person_died"), "rip"));
}

#[test]
fn a_hurt_partner_gets_a_potion_and_the_enemy_at_their_heels_shot() {
    let (c, mut v, mut brain) = out_with_rue();
    v.session.world = 1;
    assert!(brain.escort(&v).is_none());
    v.character.items[5] = 0xa22;
    v.character.items[6] = 0xa22;
    let mut foes = [3., -5.].map(|dx| {
        let mut foe = quest_tests::fixture().1.objects.remove(0);
        foe.position = Pos {
            x: 10.5 + dx,
            y: 10.5,
        };
        foe
    });
    (foes[0].id, foes[1].id) = (31, 32);
    v.objects.extend(foes);
    stand(&mut v, Pos { x: 7.5, y: 10.5 });
    for hurt in [false, true] {
        v.objects[0].hp = if hurt { 200 } else { 600 };
        let d = quest_tests::adventure(&mut brain, &v, &c);
        assert_eq!(d.goal, Goal::Fight(if hurt { 32 } else { 31 }));
        let gives = matches!(d.item, Some(Action::Drop { slot }) if slot.kind == 0xa22);
        assert_eq!(gives, hurt);
    }
    let mut bag = v.objects.pop().unwrap();
    (bag.kind, bag.contents) = (0x500, vec![0xa22]);
    assert!(brain.remark.is_none() && !brain.handed_out(&v, &bag));
    brain.dropped_health(&v);
    assert!(brain.remark.is_some());
    assert!(
        brain.handed_out(&v, &bag),
        "it does not take the potion back"
    );
}

#[test]
fn a_visit_to_the_vault_does_not_end_a_talk() {
    let (c, v, mut brain, mut society) = scene();
    hear(&mut brain, &v, &c, &mut society, "hi");
    brain.stop_chatting(v.elapsed_ms);
    let carried = brain.pack();
    society.release(1);
    let mut back = Brain::new(ARCHETYPES[0], &v);
    back.holiday.humans = brain.holiday.humans;
    back.unpack(carried, true, &mut society);
    assert_eq!(society.partner(RUE, v.elapsed_ms), None);
    let carried = back.pack();
    back.unpack(carried, false, &mut society);
    assert!(back.conversing(RUE, v.elapsed_ms) && !back.chatting(v.elapsed_ms));
    assert_eq!(society.partner(RUE, v.elapsed_ms), Some(1));
    let request = hear(&mut back, &v, &c, &mut society, "whats up");
    let messages = request.payload["scene"]["messages"].to_string();
    assert!(messages.contains("Rue: hi"), "{messages}");
    society.talk(RUE, 9, v.elapsed_ms + 90_000);
    let carried = back.pack();
    back.unpack(carried, false, &mut society);
    assert_eq!(
        society.partner(RUE, v.elapsed_ms),
        Some(9),
        "Rue found someone else"
    );
}

fn member(account: i32) -> Member {
    let name = if account == RUE { "Rue" } else { "Moss" };
    Member {
        account,
        name: name.into(),
    }
}
