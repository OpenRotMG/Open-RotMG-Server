//! One bot takes up a person's offer; the others hear it again only if that one drops out.
use super::*;
use crate::bots::adventures::{Deal, Society};

/// The program's line for a trade that falls through, worded like every other one.
pub(in crate::bots) const SORRY: &str = "sry cant";
const STANDBY_MS: u64 = 60_000;
/// By then every bot in earshot has had its first turn.
const WEIGHING_MS: u64 = 5000;
/// Longer than an errand lasts, with its trade window.
const SERVING_MS: u64 = 240_000;

/// A person's ad this player may answer once its turn comes.
#[derive(Clone, Debug)]
pub(super) struct Called {
    packet: Packet,
    account: i32,
    name: String,
    text: String,
    due: u64,
    until: u64,
}
impl Called {
    /// Whoever carries the goods goes first, then the nearest.
    pub(super) fn new(
        v: &PlayerView,
        packet: &Packet,
        (account, name): (i32, String),
        text: String,
        near: f32,
        ready: bool,
    ) -> Self {
        Self {
            packet: packet.clone(),
            account,
            name,
            text: text.trim().to_ascii_lowercase(),
            due: v.elapsed_ms + 600 + (near * 100.) as u64 + if ready { 0 } else { 2500 },
            until: v.elapsed_ms + STANDBY_MS,
        }
    }
}

/// The price in "wtb ? for 1 spd", an offer whose goods nobody could tell.
pub(super) fn open_price(text: &str, c: &Content) -> Option<Goods> {
    let text = text.trim().to_ascii_lowercase();
    let price = ["wtb ? for ", "wts ? for "]
        .iter()
        .find_map(|open| text.strip_prefix(open))?;
    parse_goods(price, c)
}

impl Market {
    /// "wts dhide for any pot" with the first potion that is a fair price, best one this player carries or owns.
    pub(super) fn any_pot(&self, text: &str, v: &PlayerView, c: &Content) -> Option<Advertisement> {
        let offer = text.trim().to_ascii_lowercase();
        let offer = offer.strip_suffix("any pot")?;
        let mut pots: Vec<_> = c
            .item_values
            .kinds()
            .filter(|k| stat_potion(c, *k))
            .collect();
        pots.sort_by_key(|k| {
            let carried = v.character.items[4..].contains(k);
            std::cmp::Reverse((carried, self.count(v, *k) > 0))
        });
        pots.into_iter().find_map(|pot| {
            let priced = format!("{offer}{}", short_name(pot, c).ok()?);
            let ad = parse_advertisement(&priced, |s| parse_goods(s, c))?;
            matches!(&ad, Advertisement::Quote([pays, asks]) if agreeable(&[asks.clone(), pays.clone()], c))
                .then_some(ad)
        })
    }
    /// The person this player is fetching goods for or about to trade with.
    pub(super) fn promised(&self) -> Option<i32> {
        let errand = self.errand.as_ref().filter(|e| e.person.is_some());
        let window = self.incoming.as_ref();
        let window = window.filter(|g| g.outbound && self.people.contains(&g.player));
        errand.map(|e| e.account).or(window.map(|g| g.account))
    }
    /// Whether bots nearby may still take up what the person called `name` just offered.
    pub(in crate::bots) fn weighs_offer(&self, name: &str, now: u64) -> bool {
        let offer = self.offered.0.as_ref();
        offer.is_some_and(|(person, at)| person == name && now < at + WEIGHING_MS)
    }
    pub(super) fn excuse(&mut self, account: i32, name: String) {
        self.released = Some(account);
        self.queue(SORRY.into(), Channel::Tell(name));
    }
    pub(in crate::bots) fn excuse_window(&mut self) {
        let window = self.incoming.as_ref();
        if let Some(g) = window.filter(|g| self.people.contains(&g.player)) {
            let (account, name) = (g.account, g.name.clone());
            self.excuse(account, name);
        }
    }
    fn stand_down(&mut self, v: &PlayerView) {
        self.end_errand(v, "offer_replaced");
        self.incoming.take_if(|g| !g.requested);
    }
    pub(in crate::bots) fn take_turn(
        &mut self,
        society: &mut Society,
        v: &PlayerView,
        c: &Content,
        future: Option<u16>,
    ) -> Result<()> {
        let (me, now) = (v.session.account, v.elapsed_ms);
        if let Some(person) = self.released.take() {
            society.drop_deal(person, me);
        }
        if let Some(person) = self.promised()
            && society
                .dealer(person, now)
                .is_some_and(|(bot, _)| bot != me)
        {
            self.stand_down(v);
        }
        if self.promised().is_none() {
            society.end_terms(me);
        }
        let Some(mut call) = self.called.0.take_if(|call| now >= call.due) else {
            return Ok(());
        };
        if society
            .dealer(call.account, now)
            .is_some_and(|(bot, text)| bot != me && text == call.text)
        {
            call.due = now + 2000;
            self.called.0 = Some(call).filter(|call| call.due < call.until);
            return Ok(());
        }
        let mut next = self.clone();
        if next.promised() == Some(call.account)
            && society
                .dealer(call.account, now)
                .is_some_and(|(_, text)| text != call.text)
        {
            next.stand_down(v);
        }
        next.hear(&call.packet, v, &v.objects, c, future, true)?;
        let promised = next.promised() == Some(call.account);
        let told = Channel::Tell(call.name.clone());
        let answers = next.outgoing.as_ref().is_some_and(|m| m.channel == told);
        if promised || answers {
            tracing::info!(account = me, peer = call.account, promised, reply = ?next.outgoing, "bot took up a person's offer");
            let lasts = if promised { SERVING_MS } else { STANDBY_MS };
            let errand = next.errand.as_ref().map(|e| &e.quote);
            let window = next.incoming.as_ref().and_then(|g| g.quote.as_ref());
            let terms = errand.or(window).filter(|_| promised);
            let terms = match terms {
                Some([give, pay]) => Some([goods_text(give, c)?, goods_text(pay, c)?]),
                None => None,
            };
            let deal = Deal {
                bot: me,
                dealer: self.name.clone(),
                person: call.name,
                text: call.text,
                terms,
                until: now + lasts,
                made: Instant::now(),
            };
            society.deal(call.account, deal);
            *self = next;
        }
        Ok(())
    }
}
