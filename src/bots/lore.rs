//! What the game's own data says about the things a chat names, so the model need not guess.
use super::*;
use crate::content::{ConsumableEffect, item_values::DEFENSE};
use pursuits::market::{Market, goods_text, named, short_name, slot_word};
use social::phrases;

const LINES: usize = 4;
const FACTS: usize = 2;
const STATS: [&str; 8] = [
    "life",
    "mana",
    "attack",
    "defense",
    "speed",
    "dexterity",
    "vitality",
    "wisdom",
];
/// Boost drinks have no price, so the price list has no short names for them.
const DRINKS: [(&str, &str); 8] = [
    ("tdef", "Tincture of Defense"),
    ("tdex", "Tincture of Dexterity"),
    ("tlife", "Tincture of Life"),
    ("tmana", "Tincture of Mana"),
    ("edef", "Effusion of Defense"),
    ("edex", "Effusion of Dexterity"),
    ("elife", "Effusion of Life"),
    ("emana", "Effusion of Mana"),
];
/// Names of items that are ordinary words too: they count only when someone asks about them.
const WORDS: &str = "acclaim ancient ass at attack bone cosmic covert crown defense divine doom drake elder ep foul \
    general guidance jug l life mana master milk moon oreo plane prot pyramid rage renewing roc \
    shadow sky speed sphinx storms valentine";
const ASKS: &[&str] = &[
    "what is",
    "what s",
    "whats",
    "wat is",
    "wats",
    "what are",
    "what r",
    "what does",
    "how much is",
    "how much are",
    "how good is",
    "how good are",
    "who uses",
    "who can use",
];
/// Words that make a question about something other than an item.
const ELSEWHERE: &str = "up that this it ur your u you ya my me i we he she they his her their these those going wrong \
    new next good best happening on here there name level lvl";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Topic {
    Item(i32),
    Dungeon(u16, &'static str),
}

fn plain(text: &str) -> String {
    crate::content::item_values::plain_name(text)
}

fn topic(name: &str, c: &Content) -> Option<Topic> {
    let single = name.strip_suffix('s').unwrap_or(name);
    [name, single].into_iter().find_map(|name| {
        let drink = DRINKS.iter().find(|(short, _)| *short == name);
        let name = drink.map_or(name, |(_, full)| full);
        named(name, c)
            .map(Topic::Item)
            .or_else(|| phrases::dungeon(name).map(|(portal, name)| Topic::Dungeon(portal, name)))
    })
}

/// What a question like "what is dhide" is about.
fn asked(text: &str) -> Option<String> {
    let text = format!(" {} ", plain(text));
    let rest = ASKS
        .iter()
        .find_map(|ask| Some(text.split_once(&format!(" {ask} "))?.1))?;
    let mut words: Vec<_> = rest.split_whitespace().collect();
    if matches!(words.first(), Some(&("a" | "an" | "the"))) {
        words.remove(0);
    }
    if let Some(end) = words.iter().position(|w| {
        matches!(
            *w,
            "do" | "for" | "worth" | "mean" | "again" | "lol" | "pls" | "plz"
        )
    }) {
        words.truncate(end);
    }
    let about_items = !words
        .iter()
        .any(|word| ELSEWHERE.split(' ').any(|w| w == *word));
    ((1..=5).contains(&words.len()) && about_items).then(|| words.join(" "))
}

/// Everything a line names, as it was written, longest names first.
fn topics(text: &str, c: &Content) -> Vec<(String, Topic)> {
    let question = asked(text);
    let text = plain(text);
    let words: Vec<_> = text.split_whitespace().collect();
    let (mut found, mut at) = (vec![], 0);
    while at < words.len() {
        let longest = 5.min(words.len() - at);
        let hit = (1..=longest).rev().find_map(|n| {
            let name = words[at..at + n].join(" ");
            let meant =
                !WORDS.split(' ').any(|word| word == name) || question.as_ref() == Some(&name);
            let topic = topic(&name, c).filter(|_| meant)?;
            Some((n, name, topic))
        });
        at += hit.as_ref().map_or(1, |(n, ..)| *n);
        found.extend(hit.map(|(_, name, topic)| (name, topic)));
    }
    found
}

/// The gear with a price that a line names, by its trade name.
pub(super) fn priced_gear(text: &str, c: &Content) -> Option<String> {
    topics(text, c).into_iter().find_map(|(_, topic)| {
        let Topic::Item(kind) = topic else {
            return None;
        };
        let gear = c.objects[&(kind as u16)].stat_increase.is_none();
        (gear && c.item_values.quote_range(kind).is_ok())
            .then(|| short_name(kind, c).ok())
            .flatten()
    })
}

/// "1", "3 to 4" or "1.5", from twelfths.
fn amount(min: u64, max: u64) -> String {
    let number = |twelfths: u64| {
        let text = format!("{:.1}", twelfths as f64 / 12.);
        text.strip_suffix(".0").map(str::to_owned).unwrap_or(text)
    };
    if min == max {
        number(min)
    } else {
        format!("{} to {}", number(min), number(max))
    }
}

fn worth(kind: i32, c: &Content) -> Result<String> {
    if c.objects[&(kind as u16)].soulbound {
        return Ok("soulbound, can't be traded".into());
    }
    if kind == DEFENSE {
        return Ok("prices are counted in these".into());
    }
    let value = c.item_values.get(kind);
    let Some((range, relation)) = value.and_then(|v| v.range.zip(v.relation.as_ref())) else {
        return Ok("you don't know what it is worth".into());
    };
    let potion = c.objects[&(relation.denomination as u16)]
        .stat_increase
        .is_some();
    let (unit, price) = if potion {
        (relation.denomination, relation.quantity)
    } else {
        (DEFENSE, range)
    };
    if price.max < 12 {
        let count = amount(144 / price.max, 144 / price.min);
        return Ok(format!(
            "{count} of them are worth 1 {}",
            short_name(unit, c)?
        ));
    }
    Ok(format!(
        "worth about {} {}",
        amount(price.min, price.max),
        short_name(unit, c)?
    ))
}

fn item(kind: i32, v: &PlayerView, c: &Content, market: &Market) -> Result<String> {
    let o = c.get(u16::try_from(kind)?)?;
    let boost = o.consumable_effects.iter().find_map(|e| match e {
        ConsumableEffect::Boost {
            index,
            amount,
            duration,
            ..
        } => Some((index, amount, duration)),
        _ => None,
    });
    let what = if let Some((id, amount)) = o.stat_increase {
        let index = crate::content::STATS.iter().position(|(s, _)| *s == id);
        let index = index.context("potion raises an unknown stat")?;
        let cap = c.classes[&v.character.class].caps[index];
        let own = v.character.base_stats[index];
        format!(
            "potion, +{amount} {} for good (you: {own} of {cap})",
            STATS[index]
        )
    } else if let Some((index, amount, duration)) = boost {
        format!(
            "drink, +{amount} {} for {} seconds",
            STATS[*index],
            duration / 1000
        )
    } else if let Some(word) = slot_word(o.slot_type) {
        let users: Vec<_> = c
            .classes
            .keys()
            .filter(|class| c.objects[*class].slots[..4].contains(&o.slot_type))
            .map(|class| c.objects[class].name.as_str())
            .collect();
        let users = if users.len() == c.classes.len() {
            "every class".into()
        } else {
            users.join(", ")
        };
        let tier = o.tier.map_or("untiered".into(), |t| format!("tier {t}"));
        format!("{tier} {word} for {users}")
    } else {
        "single-use item".into()
    };
    let own = match (market.offer(), market.count(v, kind)) {
        (Some([give, want]), _) if give.kind == kind => {
            format!("you sell it for {}", goods_text(want, c)?)
        }
        (Some([give, want]), _) if want.kind == kind => {
            format!("you want to buy it for {}", goods_text(give, c)?)
        }
        _ if v.character.items[..4].contains(&kind) => "you are wearing one".into(),
        (_, 0) => "you have none".into(),
        (_, n) => format!("you have {n}"),
    };
    Ok(format!("{}, {what}; {}; {own}", o.name, worth(kind, c)?))
}

fn dungeon(portal: u16, name: &str, c: &Content) -> Result<String> {
    Ok(match calls::reward(portal) {
        Some(potion) => format!("{name}, a dungeon; good for {}", short_name(potion, c)?),
        None => format!("{name}, a dungeon"),
    })
}

/// At most two facts about what the newest `lines` name, and a warning when the last one asks about nothing known.
pub(super) fn facts<'a>(
    lines: impl Iterator<Item = &'a str>,
    v: &PlayerView,
    c: &Content,
    market: &Market,
) -> Result<String> {
    let (mut told, mut text) = (Vec::new(), String::new());
    for (age, line) in lines.take(LINES).enumerate() {
        let mut named = topics(line, c);
        if age == 0
            && let Some(name) = asked(line)
            && named.is_empty()
            && !conversation::VOICE.to_lowercase().contains(&name)
            && !c.objects.values().any(|o| plain(&o.name).contains(&name))
        {
            text += &format!(
                "Lookup: you know no item, place or monster called \"{name}\". If they mean one, say you don't know it.\n"
            );
        }
        // "dhide for 1 spd" is about the armor.
        named.sort_by_key(|(_, topic)| {
            matches!(topic, Topic::Item(kind) if c.objects[&(*kind as u16)].stat_increase.is_some())
        });
        for (name, topic) in named {
            if told.len() < FACTS && !told.contains(&topic) {
                told.push(topic);
                let fact = match topic {
                    Topic::Item(kind) => item(kind, v, c, market)?,
                    Topic::Dungeon(portal, name) => dungeon(portal, name, c)?,
                };
                text += &format!("Lookup: {name} = {fact}.\n");
            }
        }
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(lines: &[&str]) -> String {
        let (c, mut v) = quest_tests::fixture();
        v.character.items[4] = 2771;
        facts(lines.iter().copied(), &v, &c, &Market::default()).unwrap()
    }

    #[test]
    fn a_question_about_an_item_gets_its_true_name_use_and_price() {
        // Daniel, Dec 28 2026: "idk what that is lol", then "dragonhide armor lvl 20s wear".
        let dhide = told(&["what is dhide"]);
        assert!(
            dhide.starts_with("Lookup: dhide = Drake Hide Armor, tier 9 leather armor for "),
            "{dhide}"
        );
        assert!(
            dhide.contains("Archer") && !dhide.contains("Wizard"),
            "{dhide}"
        );
        assert!(
            dhide.ends_with("; worth about 1 spd; you have 1.\n"),
            "{dhide}"
        );
        for (line, start, end) in [
            (
                "whats a dbow",
                "dbow = Doom Bow, untiered bow for ",
                "; you have none.\n",
            ),
            (
                "what does tdex do?",
                "tdex = Tincture of Dexterity, drink, +15 dexterity for 30 seconds",
                "none.\n",
            ),
            (
                "Moss what is doom worth",
                "doom = Doom Bow",
                "worth about 7 def; you have none.\n",
            ),
            (
                "what is dex",
                "dex = Potion of Dexterity, potion, +1 dexterity for good",
                "3 of them are worth 1 def; you have none.\n",
            ),
            (
                "whats udl",
                "udl = undead lair, a dungeon",
                "good for wis.\n",
            ),
        ] {
            let fact = told(&[line]);
            assert!(fact.starts_with(&format!("Lookup: {start}")), "{fact}");
            assert!(fact.ends_with(end), "{fact}");
        }
    }

    #[test]
    fn an_unknown_item_is_called_unknown_and_other_questions_are_left_alone() {
        let unknown = told(&["what is a frostfang blade"]);
        assert!(
            unknown.contains("no item, place or monster called \"frostfang blade\""),
            "{unknown}"
        );
        for line in [
            "what is that",
            "whats up",
            "whats ur name",
            "what is a godland",
            "doom is coming get a life",
            "nice hat",
        ] {
            assert_eq!(told(&[line]), "", "{line}");
        }
    }

    #[test]
    fn an_offer_brings_the_armor_from_earlier_lines_and_stays_short() {
        let facts = told(&["i buy for 1 spd", "lol", "what is dhide", "what is hydra"]);
        assert_eq!(facts.lines().count(), 2, "{facts}");
        assert!(
            facts.contains("spd = Potion of Speed") && facts.contains("dhide = Drake"),
            "{facts}"
        );
        assert!(facts.len() < 400, "{facts}");
        let once = told(&["dhide for 1 spd", "what is dhide"]);
        assert!(once.starts_with("Lookup: dhide = "), "{once}");
        assert_eq!(once.matches("Drake Hide").count(), 1, "{once}");
    }
}
