//! One bot takes up a person's offer; the others hear it again only if that one drops out.
use super::*;
use crate::bots::adventures::Society;

/// The program's line for a trade that falls through, worded like every other one.
pub(in crate::bots) const SORRY: &str = "sry cant";
const STANDBY_MS: u64 = 60_000;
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
    /// The person this player is fetching goods for or about to trade with.
    pub(super) fn promised(&self) -> Option<i32> {
        let errand = self.errand.as_ref().filter(|e| e.person.is_some());
        let window = self.incoming.as_ref();
        let window = window.filter(|g| g.outbound && self.people.contains(&g.player));
        errand.map(|e| e.account).or(window.map(|g| g.account))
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
        let told = Channel::Tell(call.name);
        let answers = next.outgoing.as_ref().is_some_and(|m| m.channel == told);
        if promised || answers {
            tracing::info!(account = me, peer = call.account, promised, reply = ?next.outgoing, "bot took up a person's offer");
            let lasts = if promised { SERVING_MS } else { STANDBY_MS };
            society.deal(call.account, me, call.text, now + lasts);
            *self = next;
        }
        Ok(())
    }
}
