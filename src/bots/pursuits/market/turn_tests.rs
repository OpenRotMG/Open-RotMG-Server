use super::tests::{nexus_peer, peer_said};
use super::*;
use crate::bots::adventures::Society;

const DHIDE: i32 = 2771;

/// A seated trader who sees the person "Peer" from `away` tiles off.
fn trader(account: i32, away: f32, carried: i32, stored: i32) -> (Content, PlayerView, Market) {
    let (c, mut v) = nexus_peer([carried, -1, -1, -1, -1, -1, -1, -1]);
    v.session.account = account;
    v.objects[0].position.x += away;
    v.player_markers = vec![crate::world::view::PlayerMarker {
        id: 9,
        account: 2,
        name: "Peer".into(),
        position: v.objects[0].position,
    }];
    let mut vault = vec![-1; 8];
    vault[0] = stored;
    let market = Market {
        name: format!("T{account}"),
        seat: Some(tile(v.position)),
        people: [9].into(),
        vault: Some(vault),
        ..Market::default()
    };
    (c, v, market)
}
/// Everyone hears `line`, then has `seconds` to act on it.
fn hear(
    crowd: &mut [(Content, PlayerView, Market)],
    society: &mut Society,
    line: &str,
    seconds: u64,
) {
    for (c, v, market) in &mut *crowd {
        market.receive(&peer_said(line), v, c, None).unwrap();
        assert!(market.outgoing.is_none(), "nobody answers at once");
    }
    wait(crowd, society, seconds);
}
fn wait(crowd: &mut [(Content, PlayerView, Market)], society: &mut Society, seconds: u64) {
    for _ in 0..seconds * 5 {
        for (c, v, market) in &mut *crowd {
            v.elapsed_ms += 200;
            market.take_turn(society, v, c, None).unwrap();
        }
    }
}
fn told(crowd: &[(Content, PlayerView, Market)]) -> Vec<Option<&str>> {
    crowd
        .iter()
        .map(|(.., market)| market.outgoing.as_ref().map(|m| m.text.as_str()))
        .collect()
}

#[test]
fn one_bot_takes_up_a_persons_offer_and_the_next_only_when_it_drops_out() {
    let mut society = Society::default();
    let mut crowd = [
        trader(11, 1., -1, DHIDE),
        trader(12, 6., DHIDE, -1),
        trader(13, 3., -1, DHIDE),
        trader(14, 0., -1, -1),
    ];
    hear(&mut crowd, &mut society, "wtb dhide for 1 spd", 10);
    assert_eq!(
        told(&crowd),
        [None, Some("deal 1 dhide for 1 spd"), None, None],
        "whoever carries it goes before nearer bots that must fetch it"
    );
    assert!(crowd[1].2.incoming.is_some(), "the trade window follows");

    let agreed = |society: &Society, now| {
        let deal = society.deal_with("Peer", now).unwrap();
        (deal.dealer.clone(), deal.terms.clone())
    };
    let terms = Some(["1 dhide", "1 spd"].map(str::to_owned));
    let now = crowd[1].1.elapsed_ms;
    assert_eq!(agreed(&society, now), ("T12".into(), terms.clone()));

    crowd[1].2.excuse_window();
    crowd[1].2.incoming = None;
    wait(&mut crowd, &mut society, 5);
    assert_eq!(
        told(&crowd),
        [Some("brb vault 1 dhide for 1 spd"), Some(SORRY), None, None],
        "the nearest of the others steps in, alone"
    );
    let now = crowd[0].1.elapsed_ms;
    assert_eq!(agreed(&society, now), ("T11".into(), terms));
    crowd[0].2.errand = None;
    wait(&mut crowd, &mut society, 1);
    assert_eq!(agreed(&society, now).1, None, "nothing is agreed any more");
}

#[test]
fn a_new_offer_replaces_the_old_one_and_a_met_offer_is_left_alone() {
    let mut society = Society::default();
    let mut crowd = [trader(11, 1., -1, DHIDE), trader(12, 2., -1, DHIDE)];
    hear(&mut crowd, &mut society, "wtb dhide for 1 spd", 5);
    assert!(crowd[0].2.errand.is_some() && crowd[1].2.outgoing.is_none());
    society.close_deal(2, crowd[0].1.elapsed_ms + 60_000);
    wait(&mut crowd, &mut society, 50);
    assert!(crowd[1].2.outgoing.is_none(), "the offer was met");

    let (.., first) = &mut crowd[0];
    first.outgoing = None;
    hear(&mut crowd, &mut society, "wtb ? for 1 def", 5);
    assert_eq!(told(&crowd), [Some("ask 1 def"), None]);
    let first = &crowd[0].2;
    assert!(first.errand.is_none(), "the dhide is no longer wanted");
}

#[test]
fn an_offer_without_an_item_is_asked_about_and_one_with_an_item_is_not() {
    for (line, answer) in [
        ("wtb ? for 1 spd", "ask 1 spd"),
        ("wtb dhide for 1 spd", "deal 1 dhide for 1 spd"),
    ] {
        let mut society = Society::default();
        let mut crowd = [trader(11, 1., DHIDE, -1), trader(12, 2., DHIDE, -1)];
        hear(&mut crowd, &mut society, line, 10);
        assert_eq!(told(&crowd), [Some(answer), None]);
    }
}

#[test]
fn an_offer_for_any_pot_is_met_with_a_fair_potion_the_bot_has() {
    const DEX: i32 = 0xa4c;
    const LIFE: i32 = 0xae9;
    let mut society = Society::default();
    let mut crowd = [trader(11, 1., LIFE, -1), trader(12, 2., DEX, -1)];
    crowd[1].1.character.items[5] = DEX;
    let line = "wts dsoul for any pot";
    hear(&mut crowd, &mut society, line, 10);
    assert_eq!(
        told(&crowd),
        [None, Some("deal 1 dex for 1 dsoul")],
        "a Life is far too much"
    );
}

#[test]
fn a_fetched_item_opens_the_trade_and_a_missing_one_is_apologized_for() {
    for found in [true, false] {
        let mut society = Society::default();
        let mut crowd = [trader(11, 1., -1, DHIDE)];
        hear(&mut crowd, &mut society, "wtb dhide for 1 spd", 5);
        let [(c, v, market)] = &mut crowd;
        assert!(market.errand.is_some());
        market.outgoing = None;
        market.vault = Some(vec![-1; 8]);
        if found {
            v.character.items[4] = DHIDE;
        }
        assert_eq!(market.errand_current(v, c, None).unwrap(), found);
        market.nexus_errand(v, &Grid::terrain(v));
        assert_eq!(market.incoming.is_some(), found);
        let apology = Message {
            text: SORRY.into(),
            channel: Channel::Tell("Peer".into()),
        };
        assert_eq!(market.outgoing, (!found).then_some(apology));
        market.take_turn(&mut society, v, c, None).unwrap();
        let holder = society.dealer(2, v.elapsed_ms).map(|(bot, _)| bot);
        assert_eq!(holder, found.then_some(11));
    }
}

#[test]
fn a_person_who_closed_a_window_can_ask_again_at_once_but_a_bot_waits() {
    for person in [true, false] {
        let (_, v, mut market) = trader(11, 1., DHIDE, -1);
        if !person {
            market.people.clear();
        }
        market.end_incoming(&v);
        market.incoming_request("Peer".into(), &v);
        assert_eq!(market.incoming.is_some(), person);
    }
}
