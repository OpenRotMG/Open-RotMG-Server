//! Oryx's Castle, where two sleeping statues guard the way on, and the Chamber, where he opens up only now and then.
use super::*;
use crate::endgame::{CASTLE, GUARDIANS, ORYX};

pub(super) const COMMANDER: u16 = 0xd7f;
pub(super) const BRUTE: u16 = 0xd82;
const BOMB: u16 = 0xd86;
const FLOOR: u16 = 0xd87;
/// A Brute more than five tiles from its prey dashes up to it, in tiles a second.
pub(super) const DASH: f32 = 11.25;

pub(super) fn castle(v: &PlayerView) -> bool {
    v.map.template.as_deref() == Some(CASTLE)
}
pub(super) fn chamber(v: &PlayerView) -> bool {
    v.map.template.as_deref() == Some("oryx-chamber")
}
pub(super) fn foe(v: &PlayerView) -> Option<&VisibleObject> {
    (v.objects.iter()).find(|o| chamber(v) && o.kind == ORYX && o.hp > 0)
}
/// How near to go to where the objective stands. The statues wake for whoever comes within four tiles.
pub(super) fn approach(v: &PlayerView) -> f32 {
    let asleep = |o: &VisibleObject| {
        GUARDIANS.contains(&o.kind) && o.hp >= o.max_hp && !progression::vulnerable(o)
    };
    if v.objects.iter().any(asleep) {
        3.5
    } else {
        8.
    }
}
/// Alone against a crowd or a Brute about to get hold of him, a player falls back the way he came and shoots what follows.
pub(super) fn swamped(
    v: &PlayerView,
    content: &Content,
    grid: &Grid,
    enemies: &[&VisibleObject],
    retreating: bool,
) -> bool {
    let near = |o: &VisibleObject, reach: f32| o.position.distance(v.position) < reach;
    if !castle(v)
        || (enemies.iter()).any(|e| GUARDIANS.contains(&e.kind) && near(e, 20.))
        || (v.objects.iter())
            .any(|o| o.account.is_some() && o.id != v.session.player && near(o, 10.))
    {
        return false;
    }
    // Falling back before a wounded Brute is in range leads nowhere: it only follows whoever comes near.
    let range = combat::range(
        v,
        &content.objects[&(v.character.items[0] as u16)].projectiles[&0],
    );
    let (grip, share) = if retreating {
        (10., 0.08)
    } else {
        (range.clamp(5.5, 8.5) - 0.5, 0.2)
    };
    let crowd: Vec<_> = (enemies.iter().copied())
        .filter(|e| !matches!(e.kind, BOMB | FLOOR) && near(e, 10.))
        .filter(|e| shot_clear(v, grid, e.position, false))
        .collect();
    (crowd.iter()).any(|e| rushing(v, content, e) && near(e, grip))
        || dodge::exposure(&dodge::foes(v, content, &crowd), v.position)
            > v.character.stats[0] as f32 * share
}
/// A Brute runs its prey down while armored, and for good once it is nearly dead; in between a sword can cut it down.
/// Longer weapons gain nothing by letting it come near.
pub(super) fn rushing(v: &PlayerView, content: &Content, e: &VisibleObject) -> bool {
    use crate::condition::{ARMORED, STUNNED, bit};
    let has = |c| e.condition_mask.is_some_and(|m| m & bit(c) != 0);
    let weapon = &content.objects[&(v.character.items[0] as u16)];
    e.kind == BRUTE
        && !has(STUNNED)
        && (combat::range(v, &weapon.projectiles[&0]) > 5. && e.hp < e.max_hp
            || has(ARMORED)
            || e.hp * 20 < e.max_hp * 7)
}
/// Worth everything a player has got.
pub(super) fn spearhead(e: &VisibleObject) -> bool {
    matches!(e.kind, BRUTE | COMMANDER) || GUARDIANS.contains(&e.kind)
}
/// Which of a crowd to shoot: a Brute kills whoever it catches, a commander replaces its insects as fast as they are shot,
/// and of the rest each one that falls is that much less fire.
pub(super) fn nuisance(e: &VisibleObject) -> f32 {
    let weight = if spearhead(e) { 10_000. } else { 1000. };
    weight / (e.hp + 200) as f32
}
/// Nothing in the Chamber moves or fires while nobody is within twenty tiles.
pub(super) const QUIET: f32 = 21.;
