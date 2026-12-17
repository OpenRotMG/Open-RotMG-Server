//! Winter in the Realm the way 2012 players lived it: chase a keepsake you lack, put your pet out, show off drops, wish people merry xmas.
use super::*;

/// Bounded so a wanted pet tips close quest choices without overriding a bot's habits or safety.
pub(super) const WANT_BONUS: f32 = 15.;
// ~46 bots share the server; an hour per bot keeps greetings occasional rather than constant.
const CHATTER_GAP_MS: u64 = 60 * 60_000;
const REPLY_GAP_MS: u64 = 10 * 60_000;
const XMAS: [&str; 4] = [
    "merry xmas",
    "merry christmas all",
    "happy holidays :)",
    "merry xmas guys",
];
const NEW_YEAR: [&str; 3] = ["happy new year!!", "happy new year :D", "hny all"];

#[derive(Default)]
pub(super) struct Holiday {
    /// The server's UTC date (YYYYMMDD), refreshed each tick from the game clock.
    pub date: u32,
    /// Visible players controlled by people, refreshed each tick; bots celebrate with them, not each other.
    pub humans: BTreeSet<i32>,
    /// The keepsake behind the current Realm quest choice, for CCTV.
    pub hunting: Option<u16>,
    pub line: Option<String>,
    held: Option<(i32, Vec<i32>)>,
    pet_tried: bool,
    next_chatter: Option<u64>,
    spoke_at: Option<u64>,
}

fn game(c: &Content) -> &crate::content::game::GameData {
    c.game
        .as_ref()
        .expect("holiday bots require compiled GameData")
}

/// A keepsake `kind` drops on `date` that the bot lacks; consumables (effusions, firecrackers) were used up, not chased.
pub(super) fn wanted(c: &Content, date: u32, kind: u16, owns: impl Fn(u16) -> bool) -> Option<u16> {
    game(c)
        .holiday_loot(kind, date)
        .flat_map(|(_, row)| row.pool.iter().copied())
        .find(|item| !c.objects[item].consumable && !owns(*item))
}

fn pet(c: &Content, item: u16) -> Option<&str> {
    c.objects[&item]
        .companion
        .as_ref()
        .filter(|p| p.permanent)
        .map(|p| p.object.as_str())
}

pub(super) fn name(c: &Content, item: u16) -> String {
    pet(c, item)
        .unwrap_or(&c.objects[&item].name)
        .to_lowercase()
}

/// Holiday items open on `date`, each with a source that drops it.
fn drops(c: &Content, date: u32) -> BTreeMap<u16, u16> {
    game(c)
        .holidays
        .iter()
        .filter(|w| w.open(date))
        .flat_map(|w| &w.loot)
        .flat_map(|(source, rows)| {
            rows.iter()
                .flat_map(move |r| r.pool.iter().map(move |item| (*item, *source)))
        })
        .collect()
}

// Calendar greetings, not drop windows: people said merry xmas on Christmas whatever the event schedule.
fn greetings(date: u32) -> Vec<&'static str> {
    let day = date % 10_000;
    let xmas = (1224..=1231).contains(&day) || day == 101;
    let new_year = day == 1231 || day == 101 || day == 102;
    let mut lines = Vec::new();
    if xmas {
        lines.extend(XMAS);
    }
    if new_year {
        lines.extend(NEW_YEAR);
    }
    lines
}

fn greeting(text: &str) -> bool {
    let text = text.to_lowercase();
    [
        "merry christmas",
        "merry xmas",
        "happy new year",
        "happy holidays",
    ]
    .iter()
    .any(|g| text.contains(g))
}

impl Holiday {
    /// One permanent pet out per session, through the ordinary use-item path.
    pub(super) fn pet_out(&mut self, v: &PlayerView, c: &Content) -> Option<Action> {
        if self.pet_tried || v.character.pet_kind.is_some() {
            return None;
        }
        let (slot, kind) = v
            .character
            .items
            .iter()
            .enumerate()
            .find(|(_, k)| **k >= 0 && pet(c, **k as u16).is_some())?;
        self.pet_tried = true;
        tracing::info!(
            account = v.session.account,
            item = kind,
            slot,
            "holiday pet brought out"
        );
        Some(Action::Use {
            slot,
            x: v.position.x,
            y: v.position.y,
        })
    }

    fn say(&mut self, v: &PlayerView, line: String, why: &'static str) {
        tracing::info!(
            account = v.session.account,
            line,
            why,
            "holiday speech queued"
        );
        self.spoke_at = Some(v.time_ms);
        self.line = Some(line);
    }

    /// Announces a holiday item only once it is actually held, and occasionally greets nearby people.
    pub(super) fn observe(&mut self, v: &PlayerView, c: &Content, seed: u64) {
        let drops = drops(c, self.date);
        let held: Vec<i32> = v
            .character
            .items
            .iter()
            .copied()
            .filter(|k| *k >= 0 && drops.contains_key(&(*k as u16)))
            .collect();
        if let Some((character, before)) = self.held.as_mut()
            && *character == v.session.character
            // Vault withdrawals and Nexus trades are not drops; "oryx dropped" must be true.
            && !matches!(v.map.template.as_deref(), Some("vault") | Some("nexus"))
            && let Some(kind) = held.iter().find(|k| {
                before
                    .iter()
                    .position(|b| b == *k)
                    .map(|i| before.swap_remove(i))
                    .is_none()
            })
        {
            let item = *kind as u16;
            let name = name(c, item);
            let pick = (seed ^ u64::from(item)) as usize % 3;
            let line = if pet(c, item).is_some() {
                [
                    format!("{name} pet!!"),
                    format!("got {name} pet :D"),
                    format!("omg {name} pet"),
                ]
            } else if drops[&item] == crate::endgame::ORYX {
                [
                    format!("oryx dropped {name} lol"),
                    format!("got {name} from oryx!!"),
                    format!("{name} from oryx :D"),
                ]
            } else {
                [
                    format!("got {name} :D"),
                    format!("{name}!!"),
                    format!("nice {name} drop"),
                ]
            };
            self.say(v, line[pick].clone(), "holiday drop announced");
        }
        self.held = Some((v.session.character, held));
        let lines = greetings(self.date);
        let near = v
            .objects
            .iter()
            .any(|o| self.humans.contains(&o.id) && o.position.distance(v.position) < 15.);
        if lines.is_empty()
            || !near
            || !matches!(v.map.template.as_deref(), Some("nexus") | Some("realm"))
        {
            return;
        }
        let next = *self
            .next_chatter
            .get_or_insert(v.time_ms + seed % (2 * CHATTER_GAP_MS));
        if v.time_ms >= next {
            self.next_chatter =
                Some(v.time_ms + CHATTER_GAP_MS + (seed ^ v.time_ms) % CHATTER_GAP_MS);
            let line = lines[(seed ^ (v.time_ms / 60_000)) as usize % lines.len()];
            self.say(v, line.into(), "holiday chatter");
        }
    }

    /// Sometimes answers a nearby person's holiday greeting in kind.
    pub(super) fn heard(&mut self, v: &PlayerView, actor: i32, text: &str, seed: u64) {
        let lines = greetings(self.date);
        if lines.is_empty()
            || !self.humans.contains(&actor)
            || !greeting(text)
            || self
                .spoke_at
                .is_some_and(|at| v.time_ms < at + REPLY_GAP_MS)
            || !(seed ^ (v.time_ms / 1000) ^ actor as u64).is_multiple_of(8)
        {
            return;
        }
        let line = lines[(seed ^ v.time_ms) as usize % lines.len()];
        self.say(v, line.into(), "holiday greeting returned");
    }
}

#[cfg(test)]
mod tests;
