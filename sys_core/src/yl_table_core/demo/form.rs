//! 验证用业务数据仅在演示功能下生成。末行缺少名称，用于验证屏幕外错误定位。
use super::super::FormTable;
use serde_json::json;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
pub fn demo_form() -> Result<FormTable, String> {
    let teams: Vec<_> = (1..=5000)
        .map(|n| json!({"label":format!("分组 {n:04}"),"value":n}))
        .collect();
    let columns = json!([
        {"label":"编号","prop":"id"},
        {"label":"任务名称","prop":"name","editProps":{"as":"input","required":true,"options":{"placeholder":"请输入任务名称","maxlength":30},"rules":[{"required":true,"min":2,"max":30,"message":"名称须填写 2 至 30 个字符"}]}},
        {"label":"数量","prop":"qty","unit":"件","editProps":{"as":"input-number","required":true,"options":{"min":0,"max":9999,"step":0.5,"precision":2}}},
        {"label":"优先级","prop":"priority","editProps":{"as":"select","required":true,"options":{"options":[{"label":"普通","value":1},{"label":"紧急","value":2},{"label":"暂缓","value":3}]}}},
        {"label":"计划日期","prop":"date","editProps":{"as":"date","required":true}},
        {"label":"执行期间","prop":"period","editProps":{"as":"date","options":{"type":"daterange"}}},
        {"label":"启用","prop":"enabled","editProps":{"as":"switch","required":true}},
        {"label":"更新时间","prop":"time","editProps":{"as":"date","options":{"type":"datetime"}}},
        {"label":"分组","prop":"team","editProps":{"as":"select","options":{"options":teams}}},
        {"label":"任务标签","prop":"extra.tags","editProps":{"as":"select","options":{"multiple":true,"maxCount":3,"allowCreate":true,"placeholder":"搜索或新建标签","options":[{"label":"审核","value":1},{"label":"归档","value":2},"回访","通知","排期","复核","统计","同步","导出",{"label":"已停用","value":0,"disabled":true}]}}},
        {"label":"处理方式","prop":"extra.mode","editProps":{"as":"select","options":{"clearable":false,"filterable":false,"options":["自动","手动"]}}}
    ]);
    let rows:Vec<_>=(1..=100).map(|id|json!({
        "__editable":id!=2,"id":id,"team":id,"name":if id==100{String::new()}else if id==4||id==5{format!("同步任务 {id} · 海南项目月度归档与跨设备数据一致性检查")}else{format!("同步任务 {id}")},
        "qty":(id!=50).then_some(id*2),"priority":id%3+1,"date":"2026-12-14","period":["2026-12-14","2026-12-20"],
        "extra":{"tags":[1,"回访"],"mode":"自动"},"enabled":id%2==1,"time":"2026-12-14 09:00:00"
    })).collect();
    let mut form = FormTable::new(&columns.to_string(), &json!(rows).to_string())?;
    form.set_disabled(2, 2, true)?;
    Ok(form)
}
