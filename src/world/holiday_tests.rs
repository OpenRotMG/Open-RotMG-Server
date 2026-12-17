use super::*;

#[test]
fn snowy_nexus_swaps_only_grass_while_the_clock_date_is_inside_its_window() {
    let content = test_content();
    let game = content.game.as_ref().unwrap();
    let map = Arc::new(Map::load(std::path::Path::new("data/nexus.wmap"), &content).unwrap());
    let ground = |name: &str| {
        *content
            .ground_names
            .iter()
            .find(|(_, n)| *n == name)
            .unwrap()
            .0
    };
    let (grass, snow) = (ground("Grass"), ground("Snow"));
    let count = |m: &Map, g| m.cells.iter().filter(|c| c.ground == g).count();
    assert!(count(&map, grass) > 0);
    let clock = crate::clock::Clock::default();
    for closed in [20261218, 20270106] {
        clock.set_utc_date(closed);
        let kept = holiday_grounds(game, "nexus", clock.utc_date(), map.clone());
        assert!(Arc::ptr_eq(&kept, &map), "{closed}");
    }
    for open in [20261219, 20261231, 20270101, 20270105] {
        clock.set_utc_date(open);
        let snowy = holiday_grounds(game, "nexus", clock.utc_date(), map.clone());
        assert_eq!(count(&snowy, grass), 0, "{open}");
        assert_eq!(count(&snowy, snow), count(&map, snow) + count(&map, grass));
        assert!(
            snowy
                .cells
                .iter()
                .zip(&map.cells)
                .all(|(a, b)| a.ground == b.ground || b.ground == grass)
        );
    }
    clock.set_utc_date(20261225);
    let vault = holiday_grounds(game, "vault", clock.utc_date(), map.clone());
    assert!(Arc::ptr_eq(&vault, &map));
}
