//! 复选框只跟随当前页的过期记录。单行复制、撤销和删除均使用实际点击行。
use super::{AppWindow, ComponentHandle, Item, LibraryBridge};
use slint::Model;

pub(super) fn reset(b: &LibraryBridge<'_>, items: &[Item]) {
    let expired: Vec<_> = items.iter().map(|item| item.expired_share_id.is_some()).collect();
    b.set_share_count(0);
    b.set_share_expired_count(expired.iter().filter(|&&v| v).count() as i32);
    b.set_share_checked(crate::model(vec![false; items.len()]));
    b.set_share_expired(crate::model(expired));
    b.set_share_active(crate::model(items.iter().map(|item| !item.key.is_empty()).collect()));
}

pub(super) fn install(ui: &AppWindow) {
    let weak = ui.as_weak();
    ui.global::<LibraryBridge>().on_mark_share(move |index, value| {
        let Some(ui) = weak.upgrade() else { return };
        let b = ui.global::<LibraryBridge>();
        if b.get_mode() != "shares" || b.get_busy() || !b.get_prompt().is_empty() { return; }
        let selected = b.get_share_checked();
        let mut count = 0;
        for (row, expired) in b.get_share_expired().iter().enumerate() {
            let checked = selected.row_data(row).unwrap_or(false);
            let next = if index == -1 || row as i32 == index { expired && value } else { checked };
            if checked != next { selected.set_row_data(row, next); }
            count += i32::from(next);
        }
        b.set_share_count(count);
    });
}

pub(super) fn selection(b: &LibraryBridge<'_>, items: &[Item], single: bool) -> Result<Vec<u64>, String> {
    if single {
        return items.get(b.get_selected() as usize)
            .and_then(|item| item.expired_share_id)
            .map(|id| vec![id]).ok_or_else(|| "只能删除已过期的分享记录".into());
    }
    let checked = b.get_share_checked();
    let ids: Vec<_> = items.iter().enumerate()
        .filter(|(i, _)| checked.row_data(*i) == Some(true))
        .filter_map(|(_, item)| item.expired_share_id)
        .collect();
    if ids.is_empty() || ids.len() != b.get_share_count() as usize {
        return Err("请重新选择已过期的分享记录".into());
    }
    Ok(ids)
}
