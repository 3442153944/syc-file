//! 浮层只保存当前单元格的编辑草稿。几何信息同时用于绘制和点击，宿主只需转发坐标。
mod layout;
mod multiple;
#[cfg(target_arch = "wasm32")]
mod paint;
mod time;
use super::{calendar::Stamp, FormTable, Kind, Value};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Label,
    Cancel,
    Apply,
    Shift(i32),
    Day(i32),
    End(usize),
    Time(usize, i32),
    TimeView,
    Choose(String),
    NextDay(i32),
    Outside,
    Shortcut(i32),
    Pick(i32),
    Create,
}
pub struct Button {
    pub bounds: [f64; 4],
    pub label: String,
    pub selected: bool,
    pub action: Action,
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
pub struct FormPanel {
    row: u32,
    col: u32,
    kind: String,
    dates: [Stamp; 2],
    invalid_input: bool,
    end: usize,
    time_view: bool,
    wheels: [time::Wheel; 3],
    range: bool,
    today: Stamp,
    cursor: Stamp,
    scroll: f64,
    hover: Option<usize>,
    filled: bool,
    // 默认直接索引共享选项。仅输入搜索词后额外保留命中的下标。
    matches: Option<Vec<usize>>,
    columns: std::sync::Arc<Vec<super::Column>>,
    selected: serde_json::Value,
    create: bool,
    multiple: bool,
    query: String,
    custom: Vec<super::Choice>,
    width: f64,
    height: f64,
    buttons: Vec<Button>,
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl FormTable {
    pub fn panel(&self, row: u32, col: u32, today: &str) -> Result<FormPanel, String> {
        if !matches!(self.control(row, col), 4 | 5) {
            return Err("该单元格不可展开".into());
        }
        let c = self.column(col)?;
        let edit = c.edit_props.as_ref().unwrap();
        let o = &edit.options;
        let value = c.read(self.row(row)?);
        let ty = o.kind.strip_prefix("old-").unwrap_or(&o.kind);
        let range = ty.ends_with("range");
        let kind = if edit.kind == Kind::Select {
            "select"
        } else {
            ty.strip_suffix("range").unwrap_or(ty)
        };
        let base = Stamp::parse(today, "date").ok_or("当前日期无效")?;
        let dates = std::array::from_fn(|i| {
            let v = if range { &value[i] } else { value };
            v.as_str()
                .and_then(|s| Stamp::parse(s, kind))
                .unwrap_or(base)
        });
        let mut p = FormPanel {
            row,
            col,
            kind: kind.into(),
            dates,
            invalid_input: false,
            end: 0,
            time_view: false,
            wheels: Default::default(),
            range,
            today: base,
            cursor: dates[0],
            scroll: 0.,
            hover: None,
            filled: !value.is_null(),
            matches: None,
            columns: self.columns.clone(),
            selected: if o.multiple && value.is_null() {
                Value::Array(vec![])
            } else {
                value.clone()
            },
            multiple: o.multiple,
            query: String::new(),
            custom: vec![],
            create: o.allow_create && o.filterable,
            width: 308.,
            height: 0.,
            buttons: vec![],
        };
        if o.multiple && o.allow_create {
            for item in value.as_array().into_iter().flatten() {
                if let Some(text) = item.as_str() {
                    if !o.options.iter().any(|v| v.value == *item) {
                        p.custom.push(super::Choice {
                            label: text.into(),
                            value: item.clone(),
                            disabled: false,
                        });
                    }
                }
            }
        }
        p.layout();
        Ok(p)
    }
}

impl FormPanel {
    fn choices(&self) -> &[super::Choice] {
        &self.columns[self.col as usize]
            .edit_props
            .as_ref()
            .unwrap()
            .options
            .options
    }
    fn count(&self) -> usize {
        self.matches
            .as_ref()
            .map_or_else(|| self.choices().len() + self.custom.len(), Vec::len)
    }
    fn choice(&self, i: usize) -> &super::Choice {
        let index = self.matches.as_ref().map_or(i, |m| m[i]);
        self.choices()
            .get(index)
            .unwrap_or_else(|| &self.custom[index - self.choices().len()])
    }
    pub fn buttons(&self) -> &[Button] {
        &self.buttons
    }
    fn add(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        label: impl Into<String>,
        selected: bool,
        action: Action,
    ) {
        self.buttons.push(Button {
            bounds: [x as f64, y as f64, w as f64, h as f64],
            label: label.into(),
            selected,
            action,
        });
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl FormPanel {
    /// 更新搜索结果或日历草稿，过滤后保留原始选项的禁用状态和业务值。
    pub fn input(&mut self, text: &str) {
        if self.kind == "select" {
            if !self.columns[self.col as usize]
                .edit_props
                .as_ref()
                .unwrap()
                .options
                .filterable
            {
                return;
            }
            self.query = text.to_owned();
            let key = text.trim().to_lowercase();
            self.matches = (!key.is_empty()).then(|| {
                self.choices()
                    .iter()
                    .chain(&self.custom)
                    .enumerate()
                    .filter(|(_, v)| v.label.to_lowercase().contains(&key))
                    .map(|(i, _)| i)
                    .collect()
            });
            self.scroll = 0.;
        } else {
            self.wheels = Default::default();
            self.invalid_input = self.range && !text.contains('~');
            for (i, part) in text
                .split('~')
                .take(if self.range { 2 } else { 1 })
                .enumerate()
            {
                if let Some(date) = Stamp::parse(part.trim(), &self.kind) {
                    self.dates[i] = date;
                    if i == 0 {
                        self.cursor = date;
                        self.filled = true;
                    }
                } else {
                    self.invalid_input = true;
                }
            }
        }
        self.layout();
    }
    /// 回车确认日历或时间滚轮上的草稿，不能使用尚未刷新的输入框旧值。
    pub fn confirm_date(&self, form: &mut FormTable) -> Result<String, String> {
        if self.invalid_input || self.kind == "select" {
            return Err("请补全有效日期".into());
        }
        let text = self.dates[..if self.range { 2 } else { 1 }]
            .iter()
            .map(|v| v.format(&self.kind))
            .collect::<Vec<_>>()
            .join(" ~ ");
        form.edit(self.row, self.col, &text)
    }
    /// 先处理精确值与自定义选项，再选择当前候选中的首个可用项。
    pub fn resolve(&self, form: &FormTable, query: &str) -> String {
        if self.create
            || query.trim().is_empty()
            || form.column(self.col).is_ok_and(|c| c.parse(query).is_ok())
            || self.choices().iter().any(|c| c.label == query)
        {
            return query.into();
        }
        (0..self.count())
            .map(|i| self.choice(i))
            .find(|v| !v.disabled)
            .map(|v| v.label.clone())
            .unwrap_or_else(|| query.into())
    }
    /// 仅为可见选项创建命中区域和文本。滚轮、触摸和滚动条共用一个像素偏移。
    pub fn scroll_by(&mut self, delta: f64) -> bool {
        if self.kind != "select" || !delta.is_finite() {
            return false;
        }
        let next = (self.scroll + delta).clamp(0., self.max_scroll());
        if self.scroll == next {
            return false;
        }
        self.scroll = next;
        self.layout();
        true
    }
    pub fn scroll_ratio(&self) -> f64 {
        if self.max_scroll() > 0. {
            self.scroll / self.max_scroll()
        } else {
            0.
        }
    }
    pub fn scroll_to_ratio(&mut self, t: f64) -> bool {
        self.scroll_by(t * self.max_scroll() - self.scroll)
    }
    /// 只有列表窗口允许拖动滚动条，底部新建和确认按钮保留自己的命中区域。
    pub fn on_scrollbar(&self, x: f64, y: f64) -> bool {
        self.kind == "select"
            && x >= self.width - 16.
            && x < self.width
            && (4.0..228.0).contains(&y)
            && self.max_scroll() > 0.
    }
    pub fn track(&self) -> Vec<f64> {
        if self.max_scroll() == 0. {
            return vec![];
        }
        let h = 224.;
        let thumb = (h * h / (h + self.max_scroll())).max(22.);
        vec![4. + self.scroll_ratio() * (h - thumb), thumb, h - thumb]
    }
    /// 和点击共用布局命中区域，避免把星期、月份标题和相邻月的占位日期显示成按钮。
    pub fn panel_cursor_role(&self, x: f64, y: f64) -> String {
        use Action::*;
        if self.on_scrollbar(x, y) {
            return "scrollbar".into();
        }
        match self.index_at(x, y).map(|i| &self.buttons[i].action) {
            Some(Label) if self.kind == "select" && self.count() > 0 => "disabled",
            Some(Apply) if self.invalid_input => "disabled",
            None | Some(Label | Outside) => "panel",
            Some(Time(..)) => "timeWheel",
            Some(Choose(_)) => "option",
            Some(Day(_) | NextDay(_)) => "day",
            Some(Shift(_) | Pick(_)) => "calendarNav",
            Some(Shortcut(_)) => "shortcut",
            Some(_) => "panelButton",
        }
        .into()
    }

    pub fn panel_cursor(&self, x: f64, y: f64) -> String {
        super::super::interaction::default_cursor(&self.panel_cursor_role(x, y)).into()
    }

    pub fn hover(&mut self, x: f64, y: f64) -> bool {
        let next = self.index_at(x, y);
        if self.hover == next {
            return false;
        }
        self.hover = next;
        true
    }
    pub fn width(&self) -> f64 {
        self.width
    }
    pub fn height(&self) -> f64 {
        self.height
    }

    /// 按下、上、右、左顺序选能完整放下浮层的一侧。狭小视口比较各方向可用缩放比例。
    pub fn place(&self, x: f64, y: f64, w: f64, h: f64, vw: f64, vh: f64) -> Vec<f64> {
        if x + w <= 0. || y + h <= 0. || x >= vw || y >= vh {
            return vec![];
        }
        let gap = 4.;
        let scale = 1f64.min(vw / self.width).min(vh / self.height);
        let limits = [
            (vh - y - h - gap) / self.height,
            (y - gap) / self.height,
            (vw - x - w - gap) / self.width,
            (x - gap) / self.width,
        ];
        let mut best = 0;
        for i in 1..4 {
            if limits[best] < scale && limits[i] > limits[best] {
                best = i
            }
        }
        let ratio = scale.min(limits[best].max(0.78));
        let (pw, ph) = (self.width * ratio, self.height * ratio);
        let (left, top) = match best {
            0 => (x, y + h + gap),
            1 => (x, y - ph - gap),
            2 => (x + w + gap, y),
            _ => (x - pw - gap, y),
        };
        vec![
            left.clamp(0., (vw - pw).max(0.)),
            top.clamp(0., (vh - ph).max(0.)),
            pw,
            ph,
        ]
    }
    /// 单日期点选即提交，范围等待第二个端点，日期时间等待明确确认。失败时保留草稿，允许直接修正。
    pub fn click(&mut self, form: &mut FormTable, x: f64, y: f64) -> Result<String, String> {
        use Action::*;
        let Some(index) = self.index_at(x, y) else {
            return Ok("stay".into());
        };
        let b = &self.buttons[index];
        // 输入不完整时禁止把上一次成功解析的日期作为本次输入提交。
        if b.action == Apply && self.invalid_input {
            return Err("请补全有效日期或重新选择日期".into());
        }
        if matches!(b.action, Day(_) | NextDay(_) | Pick(_) | Shortcut(_)) {
            self.invalid_input = false;
        }
        let value = match b.action.clone() {
            Label | Outside => return Ok("stay".into()),
            Cancel => return Ok("cancel".into()),
            Create if self.multiple => {
                let text = self.query.trim().to_owned();
                self.toggle_choice(&text, true)?;
                if !self
                    .choices()
                    .iter()
                    .chain(&self.custom)
                    .any(|v| v.label == text || super::display(&v.value) == text)
                {
                    self.custom.push(super::Choice {
                        label: text.clone(),
                        value: text.into(),
                        disabled: false,
                    });
                }
                self.input("");
                return Ok("created".into());
            }
            Choose(text) if self.multiple => {
                self.toggle_choice(&text, false)?;
                None
            }
            Apply if self.multiple => {
                self.apply_multiple(form)?;
                return Ok("saved".into());
            }
            Create => return Ok("create".into()),
            Choose(text) => Some(text),
            Apply => Some(
                self.dates[..if self.range { 2 } else { 1 }]
                    .iter()
                    .map(|d| d.format(&self.kind))
                    .collect::<Vec<_>>()
                    .join(" ~ "),
            ),
            Shift(n) => {
                self.cursor.shift(n);
                None
            }
            Day(d) | NextDay(d) => {
                let mut picked = self.cursor;
                if matches!(b.action, NextDay(_)) {
                    picked.shift(1);
                }
                picked.0[2] = d;
                let value = self.pick(picked);
                if self.kind == "datetime" && self.end == 0 {
                    self.time_view = true;
                }
                value
            }
            Pick(n) => {
                let mut picked = self.cursor;
                picked.shift(n);
                self.pick(picked)
            }
            Shortcut(i) => self.shortcut(i),
            End(i) => {
                self.end = i;
                self.wheels = Default::default();
                None
            }
            TimeView => {
                self.time_view = !self.time_view;
                self.wheels = Default::default();
                self.cursor = self.dates[self.end];
                None
            }
            Time(i, n) => {
                self.time_pick(i, n);
                None
            }
        };
        if let Some(text) = value {
            form.edit(self.row, self.col, &text)?;
            return Ok("saved".into());
        }
        self.layout();
        Ok("stay".into())
    }
}
