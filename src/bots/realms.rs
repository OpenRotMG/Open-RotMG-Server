use super::*;
use crate::world::view::OpenRealm;
use rand::seq::SliceRandom;

pub(super) fn choose(account: i32, realms: &[(i32, usize)], rng: &mut impl Rng) -> Result<i32> {
    let busiest = realms
        .iter()
        .map(|(_, count)| *count)
        .max()
        .context("no open Realm has capacity")?;
    // Attract bots to crowds without eliminating quieter outings: https://github.com/OpenRotMG/Open-RotMG-Server/issues/365
    let selected = realms
        .choose_weighted(rng, |(_, count)| if *count == busiest { 6u32 } else { 1 })
        .context("invalid Realm crowd preference weights")?
        .0;
    tracing::info!(account, choices = ?realms, busiest, selected, "autonomous Realm crowd preference sampled");
    Ok(selected)
}

fn population(name: &str) -> Result<usize> {
    let (_, counts) = name
        .rsplit_once(" (")
        .context("missing population suffix")?;
    let (count, capacity) = counts
        .strip_suffix(')')
        .and_then(|s| s.split_once('/'))
        .context("expected (population/capacity)")?;
    let count = count.parse::<usize>()?;
    let capacity = capacity.parse::<usize>()?;
    ensure!(
        count < capacity,
        "usable Realm entrance is full or has zero capacity"
    );
    Ok(count)
}

impl Brain {
    pub(super) fn realm_portal(
        &mut self,
        v: &PlayerView,
        content: &Content,
        grid: &Grid,
    ) -> Result<Option<(i32, Pos)>> {
        // The Nexus hedge route can leave sight of a portal before turning back toward it.
        if let Some((Goal::Portal(id), until, position)) = self.travel
            && self.goal == Goal::Portal(id)
            && v.time_ms < until
            && position.distance(v.position) >= crate::world::PLAYER_VIEW_RADIUS
            && !self.blocked.contains_key(&tile(position))
        {
            return Ok(Some((id, position)));
        }
        // Live: most bots saw only the new Realm's entrance on arrival, and the old Realm emptied with ten heroes left.
        // Whoever goes with others goes where they go.
        if self.group.is_none() && events::equipped(v, content) {
            let dying = |r: &&OpenRealm| r.heroes_left <= crate::world::LAST_HEROES;
            let spared = (v.map.realms.iter()).all(|r| dying(&r) || r.spares);
            // A third of those fit to help go; the new Realm's Godlands keep the others.
            let drawn = |r: &OpenRealm| {
                let seed = format!("{}:{}", r.portal, v.session.account);
                spared && events::ready(v, content) && persona::seed(&seed).is_multiple_of(3)
            };
            let realm = (v.map.realms.iter()).filter(dying).find(|r| {
                (self.pledge == Some(r.portal) || drawn(r))
                    && !self.blocked.contains_key(&tile(r.position))
            });
            if let Some(r) = realm {
                // Whoever fled that fight heals first instead of taking the nearest Realm.
                if !events::ready(v, content) {
                    return Ok(None);
                }
                if self.goal != Goal::Portal(r.portal) {
                    tracing::info!(account = v.session.account, portal = r.portal, sign = %r.sign, heroes_left = r.heroes_left, returning = self.pledge.is_some(), "autonomous Realm chosen for its last heroes");
                }
                self.pledge = Some(r.portal);
                return Ok(Some((r.portal, r.position)));
            }
        }
        let choices = v
            .objects
            .iter()
            .filter(|p| {
                p.kind == 0x712 && p.usable && !self.blocked.contains_key(&tile(p.position))
            })
            .filter(|p| {
                v.position.distance(p.position) <= 2. || grid.next(v.position, p.position).is_some()
            })
            .map(|p| {
                Ok((
                    p.id,
                    population(&p.name)
                        .with_context(|| format!("Realm portal {} {:?}", p.id, p.name))?,
                ))
            })
            .collect::<Result<Vec<_>>>()?;
        if choices.is_empty() {
            return Ok(None);
        }
        let id = match self.goal {
            Goal::Portal(id) if choices.iter().any(|(candidate, _)| *candidate == id) => id,
            _ => choose(v.session.account, &choices, &mut self.rng)?,
        };
        let portal = v
            .objects
            .iter()
            .find(|p| p.id == id)
            .context("selected Realm portal missing")?;
        Ok(Some((id, portal.position)))
    }
}
