use super::Grid;

#[test]
fn pinned_geometry_and_conditional_merges() {
    let mut g = Grid::new(50, 6, 100, 40).unwrap();
    g.set_layout(
        r#"{"columnWidths":{"2":75,"4":60},"rowHeights":{"0":50,"3":70},
      "fixedLeft":[2],"fixedRight":[4],"stickyHeader":true,
      "merges":[{"row":1,"col":0,"rows":2,"cols":2},
                {"row":4,"col":3,"rows":6,"groupBy":[1],"when":{"column":5,"equals":"开"}}]}"#,
        1.,
    )
    .unwrap();
    assert_eq!(g.extent(), [535, 2040]);
    g.scroll_to(45, 20, 380, 200);
    assert_eq!(g.cell_box(1, 1)[..4], [30, 30, 200, 80]);
    assert_eq!(g.hit(80, 54), [1, 0]);
    assert_eq!(g.hit(20, 80), [2, 2]);
    assert_eq!(g.hit(355, 0), [0, 4]);
    assert_eq!(g.neighbor(1, 0, 0, 1), [1, 3]);
    assert_eq!(g.neighbor(1, 0, 1, 0), [3, 0]);
    assert_eq!(g.position(3, 2), [0., 110.]);
    for i in 4..10 {
        g.edit(i, 1, "组".into());
        g.edit(i, 5, "开".into());
    }
    assert_eq!(g.root_cell(9, 3), [4, 3]);
    g.edit(6, 5, "关".into());
    assert_eq!(g.root_cell(9, 3), [7, 3]);
    g.set_error(8, 3, Some(0xff0000));
    assert_eq!(g.root_cell(8, 3), [8, 3]);
    g.set_error(8, 3, None);
    assert_eq!(g.root_cell(8, 3), [7, 3]);
    for y in [0, 4, 69, 120, 220, 1800] {
        g.scroll_to(52, y, 380, 200);
        let mut pixels = vec![0; 380 * 200];
        g.visit_boxes(|row, col, [x, y, w, h, l, t, r, b]| {
            for py in y.max(t)..(y + h).min(b) {
                for px in x.max(l)..(x + w).min(r) {
                    if px % 29 == 0 && py % 7 == 0 {
                        assert_eq!(g.hit(px as u32, py as u32), [row, col]);
                    }
                    pixels[(py * 380 + px) as usize] += 1;
                }
            }
            Ok::<_, ()>(())
        })
        .unwrap();
        assert!(pixels.iter().all(|&n| n == 1));
    }
}

#[test]
fn layout_errors_preserve_last_geometry() {
    let mut g = Grid::new(20, 10, 200, 80).unwrap();
    g.set_layout(r#"{"columnWidths":{"0":55},"rowHeights":{"2":30}}"#, 2.)
        .unwrap();
    for bad in [
        r#"{"fixedLeft":[2],"fixedRight":[2]}"#,
        r#"{"stickyHeader":true,"merges":[{"row":0,"col":1,"rows":2}]}"#,
        r#"{"merges":[{"row":1,"col":1,"rows":3},{"row":3,"col":1}]}"#,
        r#"{"rowHeights":{"1":0}}"#,
    ] {
        assert!(g.set_layout(bad, 1.).is_err());
        assert_eq!(g.cell_box(2, 0)[..4], [0, 160, 110, 60]);
    }
}

#[test]
fn header_groups_and_resize_handles() {
    let mut g = Grid::new(10, 6, 100, 40).unwrap();
    g.set_layout(
        r#"{"stickyHeader":true,"fixedRight":[5],
    "headerGroups":[{"label":"分组","col":1,"cols":3},{"label":"子组","col":2,"cols":2,"level":1}],
    "headerHeights":{"0":30,"1":32,"2":38},
    "merges":[{"row":0,"col":2,"cols":2},{"row":2,"col":1,"rows":2}]}"#,
        1.,
    )
    .unwrap();
    g.scroll_to(0, 0, 550, 260);
    assert_eq!(g.extent(), [600, 460]);
    assert_eq!(g.cell_box(0, 0)[..4], [0, 0, 100, 100]);
    assert_eq!(g.cell_box(0, 1)[..4], [100, 30, 100, 70]);
    assert_eq!(g.cell_box(0, 3)[..4], [200, 62, 200, 38]);
    assert_eq!(g.hit(310, 10), [0, 1]);
    assert_eq!(g.hit(310, 48), [0, 2]);
    assert_eq!(g.hit(310, 80), [0, 2]);
    assert!(g.resize_target(200, 15, 3).is_empty());
    assert!(g.resize_target(15, 30, 3).is_empty());
    assert!(g.resize_target(150, 180, 3).is_empty());
    assert_eq!(g.resize_target(150, 220, 3), [2, 3, 40, 1]);
    assert_eq!(g.resize_target(400, 15, 3), [1, 3, 100, 1]);
    assert_eq!(g.resize_target(450, 15, 3), [1, 5, 100, -1]);
    g.scroll_to(40, 55, 550, 260);
    assert_eq!(g.resize_target(360, 15, 3), [1, 3, 100, 1]);
    assert_eq!(g.resize_target(240, 62, 3), [3, 1, 32, 1]);
    for invalid in [
        r#"{"headerGroups":[{"label":"越级","col":1,"cols":2,"level":1}]}"#,
        r#"{"fixedLeft":[1],"headerGroups":[{"label":"跨区","col":1,"cols":2}]}"#,
        r#"{"merges":[{"row":0,"col":0,"rows":2}]}"#,
    ] {
        assert!(g.set_layout(invalid, 1.).is_err());
        assert_eq!(g.extent(), [600, 460]);
    }
}

#[test]
fn alignment_inherits_each_axis_and_follows_the_merged_root() {
    let mut g = Grid::new(10, 5, 100, 40).unwrap();
    g.set_layout(
        r#"{
        "align":"right","verticalAlign":"bottom",
        "columnAlignments":{"2":{"align":"center"}},
        "cellAlignments":[{"row":3,"col":2,"verticalAlign":"top"},{"row":2,"col":2,"align":"left"}],
        "merges":[{"row":3,"col":2,"cols":2}]
    }"#,
        1.,
    )
    .unwrap();
    assert_eq!(g.cell_alignment(1, 1), [2, 2]);
    assert_eq!(g.cell_alignment(1, 2), [1, 2]);
    assert_eq!(g.cell_alignment(2, 2), [0, 2]);
    assert_eq!(g.cell_alignment(3, 3), [1, 0]);
    assert!(g.set_layout(r#"{"align":"unknown"}"#, 1.).is_err());
    assert_eq!(g.cell_alignment(3, 2), [1, 0]);
}

#[test]
fn wrap_rules_override_only_the_target() {
    let mut g = Grid::new(10000, 100, 100, 40).unwrap();
    g.set_layout(r#"{"wrap":true,"columnAlignments":{"2":{"wrap":false}},"cellAlignments":[{"row":1,"col":2,"wrap":true}]}"#,1.).unwrap();
    g.scroll_to(0, 0, 300, 120);
    assert_eq!(g.wrap_targets().len(), 18);
    assert!(g.cell_wrap(2, 1));
    assert!(!g.cell_wrap(2, 2));
    g.set_cell_wrap(2, 2, Some(true));
    g.set_cell_wrap(1, 2, Some(false));
    assert!(g.cell_wrap(2, 2));
    assert!(g.cell_wrap(1, 2));
    g.set_cell_wrap(2, 2, None);
    assert!(!g.cell_wrap(2, 2));
}

#[test]
fn nested_rows_preserve_parent_coordinates_and_takeover() {
    let mut g = Grid::new(20, 4, 100, 40).unwrap();
    g.set_layout(
        r#"{"stickyHeader":true,"fixedLeft":[0],"subtables":[
        {"row":1,"weights":[1,3],"rowHeight":30,"data":[["标题","状态"],["甲","完成"]]},
        {"row":2,"col":1,"weights":[2,1],"rowHeight":26,"data":[["一","二"],["三","四"]]}
    ]}"#,
        1.,
    )
    .unwrap();
    g.scroll_to(0, 0, 300, 210);
    assert_eq!(g.extent(), [400, 872]);
    assert_eq!(g.cell_box(1, 1)[..4], [100, 40, 100, 40]);
    assert_eq!(g.cell_box(2, 1)[..4], [100, 140, 100, 52]);
    assert_eq!(g.subtable_hit(74, 109), [0, 0, 0]);
    assert_eq!(g.subtable_hit(75, 110), [0, 1, 1]);
    assert_eq!(g.subtable_hit(165, 165), [1, 0, 0]);
    assert_eq!(g.subtable_hit(166, 166), [1, 1, 1]);
    assert_eq!(g.hit(115, 193), [3, 1]);
    assert!(g.is_taken_over(2, 1));
    assert_eq!(g.resize_target(120, 80, 2), [2, 1, 40, 1]);
    g.scroll_to(40, 60, 300, 210);
    assert!(g.subtable_hit(20, 35).is_empty());
    assert!(g.subtable_hit(99, 90).is_empty());
    assert_eq!(g.subtable_hit(130, 90), [1, 0, 1]);
    g.set_render(r#"{"rows":{"1":{"takeover":true}},"columns":{"3":{"takeover":true}},"cells":[[1,3,{"takeover":false}]]}"#,true).unwrap();
    assert!(g.is_taken_over(1, 2) && g.is_taken_over(3, 3) && !g.is_taken_over(1, 3));
    assert!(g
        .set_layout(
            r#"{"subtables":[{"row":1,"data":[["错"]],"weights":[1,1]}]}"#,
            1.
        )
        .is_err());
    assert_eq!(g.extent(), [400, 872]);
    g.set_layout("{}", 1.).unwrap();
    assert_eq!(g.extent(), [400, 800]);
    assert!(!g.is_taken_over(2, 1));
}
