use super::*;
#[test]
fn typed_paste_and_permissions() {
    let mut f=FormTable::new(r#"[{"label":"数量","prop":"n","editProps":{"as":"input-number","required":true,"options":{"min":0,"precision":2}}},
        {"label":"状态","prop":"s","editProps":{"as":"select","options":{"options":[{"label":"甲","value":7}]}}},
        {"label":"启用","prop":"b","editProps":{"as":"switch","required":true}}]"#,r#"[{"__editable":true},{}]"#).unwrap();
    f.paste(0, 0, "0\t甲\t关").unwrap();
    assert_eq!(f.rows[0], json!({"__editable":true,"n":0,"s":7,"b":false}));
    assert_eq!(f.validate_detail(None).unwrap(), "[]");
    for text in ["1\t乙", "2\n3", "-1", "1.234", "inf", ""] {
        assert!(f.paste(0, 0, text).is_err());
        assert_eq!(f.rows[0]["n"], 0);
    }
    f.set_disabled(0, 1, true).unwrap();
    assert!(f.paste(0, 0, "1\t甲").is_err());
    assert_eq!(f.rows[0]["n"], 0);
    f.reset_row(0).unwrap();
    assert_eq!(f.errors(None).len(), 2);
    f.set_editable(0, false).unwrap();
    assert!(f.errors(None).is_empty());
}
#[test]
fn calendar_and_rules() {
    let mut f=FormTable::new(r#"[{"label":"期间","prop":"a","editProps":{"as":"date","options":{"type":"daterange"}}},
        {"label":"备注","prop":"b","rules":[{"min":2,"message":"太短"}],"editProps":{"required":true}}]"#,r#"[{"__editable":true}]"#).unwrap();
    assert_eq!(
        f.edit(0, 0, "20240229~20240301").unwrap(),
        "2024-02-29 ~ 2024-03-01"
    );
    assert!(f.edit(0, 0, "20250229~20250301").is_err());
    assert!(f.edit(0, 0, "20250302~20250301").is_err());
    assert_eq!(f.edit(0, 1, "字").unwrap_err(), "太短");
    f.edit(0, 1, "").unwrap();
    f.preview(0, 1, "两个字").unwrap();
    assert!(f.rows[0]["b"].is_null());
}
#[test]
fn select_shorthand_and_offscreen_errors() {
    let mut f=FormTable::new(r#"[{"prop":"level","label":"等级","editProps":{"as":"select","options":{"options":[0,"普通",{"label":"历史","value":3,"disabled":true}]}}}]"#,r#"[{"__editable":true,"level":3},{"__editable":true,"level":9}]"#).unwrap();
    assert!(f.errors(Some(0)).is_empty());
    assert_eq!(f.errors(None)[0]["index"], 1);
    assert!(f.edit(1, 0, "历史").is_err());
    f.edit(1, 0, "0").unwrap();
    assert_eq!(f.rows[1]["level"], 0);
    assert!(f.errors(None).is_empty());
}
#[cfg(feature = "yl_table_demo")]
#[test]
fn control_values_and_anchor() {
    let mut f = crate::yl_table_core::demo::demo_form().unwrap();
    assert_eq!(f.step_number(0, 2, true).unwrap(), "2.5");
    assert_eq!(f.step_number(0, 2, false).unwrap(), "2");
    assert!(f.step_number(2, 2, true).is_err());
    assert_eq!(f.toggle(0, 6).unwrap(), "关");
    assert!(f.toggle(1, 6).is_err());
    let mut p = f.panel(0, 7, "2026-01-01").unwrap();
    for (x, y, side) in [(0., 0., 0), (0., 540., 1), (0., 280., 2), (760., 280., 3)] {
        let area = p.place(x, y, 224., 40., 1000., 600.);
        assert!(match side {
            0 => area[1] >= y + 40.,
            1 => area[1] + area[3] <= y,
            2 => area[0] >= x + 224.,
            _ => area[0] + area[2] <= x,
        });
    }
    for a in [
        Action::Day(17),
        Action::Time(3, 1),
        Action::Time(4, -1),
        Action::Apply,
    ] {
        let [x, y, ..] = p.buttons().iter().find(|b| b.action == a).unwrap().bounds;
        p.click(&mut f, x + 1., y + 1.).unwrap();
    }
    assert_eq!(f.text(0, 7).unwrap(), "2026-12-17 10:59:00");
}

#[test]
fn compact_dates_and_filtered_selection() {
    assert_eq!(date::format_input("20261214 ~ ", "daterange"), "2026-12-14");
    assert_eq!(
        date::format_input("2026121409", "datetime"),
        "2026-12-14 09"
    );
    assert!(date::parse("20260229", "date").is_err());
    let mut f=FormTable::new(r#"[{"prop":"level","label":"等级","editProps":{"as":"select","required":true,"options":{"options":["urgent","普通",{"label":"紧急","value":3,"disabled":true}]}}}]"#,r#"[{"__editable":true,"level":"普通"}]"#).unwrap();
    let mut p = f.panel(0, 0, "2026-12-14").unwrap();
    p.input("UR");
    assert_eq!(p.resolve(&f, "UR"), "urgent");
    p.input("急");
    assert!(f.edit(0, 0, &p.resolve(&f, "急")).is_err());
    f.clear_input(0, 0).unwrap();
    assert_eq!(f.errors(None).len(), 1);
    f.set_disabled(0, 0, true).unwrap();
    assert!(f.clear_input(0, 0).is_err());
}
#[cfg(feature = "yl_table_demo")]
#[test]
fn popup_modes_and_virtual_window() {
    let mut f = crate::yl_table_core::demo::demo_form().unwrap();
    let single = f.panel(0, 4, "2026-12-14").unwrap();
    assert_eq!(single.width(), 224.);
    assert!(!single.buttons().iter().any(|b| matches!(
        b.action,
        Action::Shortcut(_) | Action::NextDay(_) | Action::Apply
    )));
    let mut range = f.panel(0, 5, "2026-12-14").unwrap();
    for a in [Action::Day(29), Action::NextDay(4)] {
        let [x, y, ..] = range
            .buttons()
            .iter()
            .find(|b| b.action == a)
            .unwrap()
            .bounds;
        range.click(&mut f, x + 2., y + 2.).unwrap();
    }
    assert_eq!(f.text(0, 5).unwrap(), "2026-12-29 ~ 2027-01-04");
    let mut list = f.panel(0, 8, "2026-12-14").unwrap();
    for t in [0., 0.20133, 0.8, 1.] {
        list.scroll_to_ratio(t);
        assert!(list.buttons().len() <= 8);
    }
    assert_eq!(list.buttons().last().unwrap().label, "分组 5000");
    list.input("4999");
    assert_eq!(list.buttons().len(), 1);
    assert_eq!(list.buttons()[0].label, "分组 4999");
    assert!(list.track().is_empty());
}
#[cfg(feature = "yl_table_demo")]
#[test]
fn reverse_switch_and_panel_from_current_position() {
    let mut f = crate::yl_table_core::demo::demo_form().unwrap();
    assert_eq!(f.animate_toggle(0, 6, 0.).unwrap(), 3);
    assert_eq!(f.text(0, 6).unwrap(), "关");
    let middle = f.switch_frames(90.)[2];
    assert!((65..=69).contains(&middle));
    assert_eq!(f.animate_toggle(0, 6, 90.).unwrap() as u32, middle);
    assert_eq!(f.switch_frames(300.), [0, 6, 3]);
    assert!(f.switch_frames(301.).is_empty());
    f.animate_toggle(0, 6, 400.).unwrap();
    f.reset_row(0).unwrap();
    assert!(f.switch_frames(420.).is_empty());
    f.panel_transition(true, 0., false);
    assert_eq!(f.panel_fraction(80.), 0.5);
    f.panel_transition(false, 80., true);
    assert_eq!(f.panel_fraction(80.), 0.5);
    assert!(f.panel_fraction(110.) < 0.5);
    assert_eq!(f.panel_fraction(201.), 0.);
}
#[cfg(feature = "yl_table_demo")]
#[test]
fn wheel_scroll_wrap_drag_and_snap() {
    let mut f = crate::yl_table_core::demo::demo_form().unwrap();
    let mut p = f.panel(0, 7, "2026-12-14").unwrap();
    let [x, y, ..] = p
        .buttons()
        .iter()
        .find(|b| b.action == Action::TimeView)
        .unwrap()
        .bounds;
    p.click(&mut f, x + 2., y + 2.).unwrap();
    let centered = |p: &FormPanel, col| {
        p.buttons()
            .iter()
            .find(|b| matches!(b.action,Action::Time(i,_) if i==col) && b.selected)
            .unwrap()
            .label
            .clone()
    };
    assert_eq!(centered(&p, 3), "09");
    p.time_scroll(1, -100.);
    assert!(p.sample_time(0., false));
    assert_eq!(centered(&p, 4), "00");
    p.sample_time(200., false);
    assert_eq!(centered(&p, 4), "59");
    p.time_drag(0, -67., false);
    p.time_drag(0, 0., true);
    p.sample_time(300., true);
    assert_eq!(centered(&p, 3), "11");
    assert_eq!(f.text(0, 7).unwrap(), "2026-12-14 09:00:00");
    let [x, y, ..] = p
        .buttons()
        .iter()
        .find(|b| b.action == Action::Apply)
        .unwrap()
        .bounds;
    p.click(&mut f, x + 2., y + 2.).unwrap();
    assert_eq!(f.text(0, 7).unwrap(), "2026-12-14 11:59:00");
}

#[test]
fn nested_fields_and_atomic_events() {
    let cols = r#"[{"label":"标题","prop":"info.title","editProps":{"options":{"maxlength":2}}},
        {"label":"数量","prop":"info.count","editProps":{"as":"input-number","options":{"min":1}}}]"#;
    let mut f = FormTable::new(
        cols,
        r#"[{"__editable":true},{"__editable":true,"info.title":"旧"}]"#,
    )
    .unwrap();
    f.watch_field(0, true).unwrap();
    assert!(f.paste(0, 0, "标题\t0").is_err());
    assert!(f.take_change(0, 0).is_none());
    assert!(f.rows[0].get("info").is_none());
    f.paste(0, 0, "新😀\t3").unwrap();
    assert_eq!(f.rows[0]["info"]["title"], "新😀");
    let event: Value = serde_json::from_str(&f.take_change(0, 0).unwrap()).unwrap();
    assert_eq!(event["row"]["info"]["count"].as_f64(), Some(3.));
    assert!(f.take_change(0, 0).is_none());
    assert!(f.edit(0, 0, "超出限制").is_err());
    f.edit(1, 0, "新").unwrap();
    assert_eq!(f.rows[1]["info.title"], "新");
    assert!(f.rows[1].get("info").is_none());
    assert!(FormTable::new(cols, r#"[{"info":false}]"#).is_err());
    assert!(FormTable::new(
        r#"[{"label":"父","prop":"a"},{"label":"子","prop":"a.b"}]"#,
        "[]"
    )
    .is_err());
}

#[test]
fn multiple_selection_clipboard_and_permissions() {
    let mut f=FormTable::new(r#"[{"label":"类别","prop":"detail.k","editProps":{"as":"select","required":true,
      "options":{"multiple":true,"maxCount":2,"options":[{"label":"一、二","value":1},{"label":"关闭","value":false},{"label":"禁用","value":2,"disabled":true}]}}},
      {"label":"方式","prop":"mode","editProps":{"as":"select","options":{"options":["自动"],"clearable":false,"filterable":false}}}]"#,
      r#"[{"__editable":true,"mode":"自动"}]"#).unwrap();
    let text = r"一\、二、关闭";
    assert_eq!(f.edit(0, 0, text).unwrap(), text);
    assert_eq!(f.rows[0]["detail"]["k"], json!([1, false]));
    assert!(f.edit(0, 0, "1、1").is_err());
    assert!(f.edit(0, 0, "禁用").is_err());
    assert!(f.edit(0, 0, "").is_err());
    assert!(f.clear_input(0, 1).is_err());
    let mut p = f.panel(0, 0, "2026-12-14").unwrap();
    f.set_disabled(0, 0, true).unwrap();
    assert!(p.apply_multiple(&mut f).is_err());
    p.input("关闭");
    assert!(p.buttons()[0].selected);
    f.set_disabled(0, 0, false).unwrap();
    f.clear_input(0, 0).unwrap();
    assert_eq!(f.rows[0]["detail"]["k"], json!([]));
    assert_eq!(f.errors(None).len(), 1);
}
#[test]
fn review_advances_once_per_commit_and_wraps() {
    let mut f=FormTable::new(r#"[{"prop":"a","label":"甲","editProps":{"required":true}},{"prop":"b","label":"乙","editProps":{"required":true}}]"#,r#"[{"__editable":true},{"__editable":true}]"#).unwrap();
    let errors: Value = serde_json::from_str(&f.start_review()).unwrap();
    assert_eq!(errors.as_array().unwrap().len(), 4);
    assert!(f.edit(0, 1, "").is_err());
    assert!(f.take_review().is_none());
    f.edit(0, 1, "乙").unwrap();
    let read =
        |f: &mut FormTable| serde_json::from_str::<Value>(&f.take_review().unwrap()).unwrap();
    let first = read(&mut f);
    assert_eq!(first["next"]["index"], 1);
    f.paste(1, 0, "一\t二").unwrap();
    let next = read(&mut f);
    assert_eq!(next["count"], 1);
    assert_eq!(next["next"]["index"], 0);
    f.set_editable(0, false).unwrap();
    assert_eq!(read(&mut f)["count"], 0);
    assert!(f.take_review().is_none());
}

#[test]
fn unit_is_display_only() {
    let f=FormTable::new(r#"[{"prop":"n","label":"重量","unit":"kg","editProps":{"as":"input-number","options":{"unit":"克"}}}]"#,r#"[{"n":0,"__editable":true}]"#).unwrap();
    let mut g = crate::yl_table_core::Grid::new(2, 1, 180, 40).unwrap();
    f.populate(&mut g).unwrap();
    assert_eq!(g.cell_unit(0, 0), "");
    assert_eq!(g.cell_unit(1, 0), "克");
    assert_eq!(f.text(0, 0).unwrap(), "0");
    assert_eq!(f.totals("[]", false).unwrap(), "[0.0]");
    g.set_render(r#"{"cells":[[1,0,{"unit":"mg"}]]}"#, true)
        .unwrap();
    assert_eq!(g.cell_unit(1, 0), "mg");
    g.set_render(r#"{"cells":[[1,0,{"unit":""}]]}"#, true)
        .unwrap();
    assert_eq!(g.cell_unit(1, 0), "");
    assert_eq!(g.edited(1, 0).as_deref(), Some("0"));
}
