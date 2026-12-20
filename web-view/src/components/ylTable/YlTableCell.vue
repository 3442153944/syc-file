<template>
  <div
      class="yl-table-cell"
      ref="cellRef"
      @mouseenter="mountTip"
      @mouseleave="unmountTip"
      :class="{ 'yl-table-cell-text-overflow': column.textOverflow, 'yl-table-cell-error': !!cellError }"
      :style="{ textAlign: column.align || 'center' }"
      :title="cellError || editTitle"
  >
    <!-- 展开列箭头：图标字体改成文本符号，class / 点击逻辑保持不变 -->
    <span
        v-if="column.type === '__expand'"
        class="mt-expand-icon"
        @click.stop="toggleExpand(row)"
    >
      <NIcon :size="12">
        <ChevronDown v-if="isRowExpanded(row)" />
        <ChevronRight v-else />
      </NIcon>
    </span>

    <!-- 序号列 -->
    <span v-else-if="column.type === 'index'">{{ displayIndex + 1 }}</span>

    <!-- 多选列：:value/@on-change → :checked/@update:checked -->
    <NCheckbox
        v-else-if="column.type === 'selection'"
        :checked="isRowSelected(row)"
        :disabled="resolveSelectionDisabled(column.disabled, row)"
        @update:checked="(val: boolean) => handleRowSelect(row, val)"
    />

    <!-- 自定义插槽列 -->
    <div v-else-if="column.customSlot && getSlot(column.customSlot)"
        :class="{ 'yl-table-cell-nowrap yl-table-cell-custom-nowrap': resolveNoWrap(column) }"
        @mouseenter="setCustomTitle">
      <SlotOutlet
        :name="column.customSlot"
        :scope="{ row, index }"
      />
    </div>

    <!-- 可编辑列 -->
    <template v-else-if="row.__editable && column.editProps">
      <!-- 校验容器由 FormItem 换成普通 div：naive-ui 不注册表单，校验统一走数据侧 useTableValidate -->
      <div
          v-if="column.editProps.as === 'switch'"
          class="mt-inline-edit-item"
          :class="{ 'yl-cell-error': cellError }"
          @change="clearEditError"
      >
        <label class="mt-switch" @click.stop>
          <input
              type="checkbox"
              :checked="tableFormModel.tableData[index][column.prop]"
              :disabled="resolveDisabled(column.editProps?.disabled, row)"
              @change="onSwitchChange($event, index, column.prop)"
          />
          <span class="mt-switch-slider"></span>
        </label>
      </div>
      <div
          v-else
          class="mt-inline-edit-item"
          :class="{ 'yl-cell-error': cellError }"
          @input="clearEditError"
          @change="clearEditError"
      >
        <NInput
            v-if="!column.editProps.as || column.editProps.as === 'input'"
            v-model:value="tableFormModel.tableData[index][column.prop]"
            :placeholder="column.editProps.options?.placeholder"
            clearable
            :disabled="resolveDisabled(column.editProps?.disabled, row)"
            v-bind="column.editProps.options"
            v-on="naiveEditEvents"
        />
        <!-- 选项由 selectOptions 计算属性提供；naive-ui 浮层默认挂 body，transfer 不再需要 -->
        <NSelect
            v-else-if="column.editProps.as === 'select'"
            v-model:value="tableFormModel.tableData[index][column.prop]"
            :disabled="resolveDisabled(column.editProps?.disabled, row)"
            clearable
            v-bind="column.editProps.options"
            :options="selectOptions"
            v-on="naiveEditEvents"
        />
        <!-- 区间选择：自研 DateRangePicker → NDatePicker type="daterange"（保留 v-model 和 disabled） -->
        <NDatePicker
            v-else-if="column.editProps.as === 'date' && isRangeType(column.editProps.options?.type) && !isOldRangeType(column.editProps.options?.type)"
            v-model:value="datePickerValue"
            :disabled="resolveDisabled(column.editProps?.disabled, row)"
            :type="rangePickerType"
            clearable
            style="width: 100%"
            v-bind="column.editProps.options"
            v-on="naiveEditEvents"
        />
        <!-- 单日期 / 旧版区间：旧版 type 原样透传（old 前缀先剥掉），clearable 保留 -->
        <NDatePicker
            v-else-if="column.editProps.as === 'date'"
            v-model:value="datePickerValue"
            :disabled="resolveDisabled(column.editProps?.disabled, row)"
            clearable
            style="width: 100%"
            v-bind="column.editProps.options"
            :type="singlePickerType"
            v-on="naiveEditEvents"
            @input.capture="(e: Event) => handleDateInputFormat(e, index, column.prop, column.editProps.options?.type)"
        />
        <YlInputNumber
            v-else-if="column.editProps.as === 'input-number'"
            v-model="numberEditValue"
            :disabled="resolveDisabled(column.editProps?.disabled, row)"
            :placeholder="column.editProps.options?.placeholder"
            style="width: 100%"
            v-bind="column.editProps.options"
            v-on="rawEditEvents"
        />
      </div>
    </template>

    <!-- 只读展示列 -->
    <template v-else>
      <template v-if="column.render && typeof column.render === 'function'">
        <div :class="{ 'yl-table-cell-nowrap yl-table-cell-custom-nowrap': resolveNoWrap(column) }"
            @mouseenter="setCustomTitle">
          <RenderWrapper
            :column="column"
            :index="index"
            :render-fn="column.render"
            :row="row"
          />
        </div>
      </template>

      <template v-else-if="column.render && typeof column.render === 'object'">
        <!-- 只读图标：动态 type 无法逐一映射到 @vicons，用文本符号 + NIcon 承接 size/color -->
        <NIcon
            v-if="column.render.as === 'icon'"
            v-bind="column.render.options"
            class="yl-table-render-icon"
        ><component :is="resolveIconComponent(getNestedValue(row, column.prop))" /></NIcon>
        <YlTableSwitch
            v-else-if="column.render.as === 'switch'"
            :row="row"
            :prop="column.prop"
            :options="column.render.options"
        />
      </template>

      <template v-else-if="column.formatter">
        <NTooltip
            v-if="needTooltip && tipMounted"
            ref="tipRef"
            :show="tipMounted"
            trigger="manual"
            placement="top"
            :max-width="300"
            :keep-alive-on-hover="false"
            :content-style="{ pointerEvents: 'none' }"
        >
          <template #trigger>
            <span :class="{ 'yl-table-cell-nowrap': resolveNoWrap(column) }">{{ column.formatter(row) }}</span>
          </template>
          {{ column.formatter(row) }}
        </NTooltip>
        <span v-else :class="{ 'yl-table-cell-nowrap': resolveNoWrap(column) }">{{ column.formatter(row) }}</span>
      </template>

      <YlTableActions
          v-else-if="column.actions"
          :actions="resolveActions(column.actions, row, index) || []"
          :row="row"
          :align="column.align"
          @act="onAct($event, row)"
      />

      <div
          v-else-if="displayFormat === 'price'"
          class="mt-price"
      >{{ applyFormat(displayFormat, getNestedValue(row, column.prop)) }}</div>
      <template v-else-if="displayFormat">
        <NTooltip
            v-if="needTooltip && tipMounted"
            ref="tipRef"
            :show="tipMounted"
            trigger="manual"
            placement="top"
            :max-width="300"
            :keep-alive-on-hover="false"
            :content-style="{ pointerEvents: 'none' }"
        >
          <template #trigger>
            <span :class="{ 'yl-table-cell-nowrap': resolveNoWrap(column) }">
              {{ applyFormat(displayFormat, getNestedValue(row, column.prop)) }}
            </span>
          </template>
          {{ applyFormat(displayFormat, getNestedValue(row, column.prop)) }}
        </NTooltip>
        <span v-else :class="{ 'yl-table-cell-nowrap': resolveNoWrap(column) }">{{ applyFormat(displayFormat, getNestedValue(row, column.prop)) }}</span>
      </template>

      <template v-else>
        <NTooltip
            v-if="needTooltip && tipMounted"
            ref="tipRef"
            :show="tipMounted"
            trigger="manual"
            placement="top"
            :max-width="300"
            :keep-alive-on-hover="false"
            :content-style="{ pointerEvents: 'none' }"
        >
          <template #trigger>
            <span :class="{ 'yl-table-cell-nowrap': resolveNoWrap(column) }">
              {{ defaultDisplayValue }}
            </span>
          </template>
          {{ defaultDisplayValue }}
        </NTooltip>
        <span v-else :class="{ 'yl-table-cell-nowrap': resolveNoWrap(column) }">{{ defaultDisplayValue }}</span>
      </template>
    </template>
  </div>
</template>

<script lang="ts" setup>
import { computed, inject, watch, type Component, type FunctionalComponent } from 'vue';
import { NCheckbox, NDatePicker, NIcon, NInput, NSelect, NTooltip } from 'naive-ui';
import { Check, Times, Trash, Edit, Plus, Minus, ChevronDown, ChevronRight, ChevronUp, ChevronLeft, EllipsisH, Circle } from '@vicons/fa';
import { useTextTooltip } from './composables/useTextTooltip';
import { TableContextKey } from './context';
import {
  parseCompactDate,
  resolveCompactDateType,
  isRangeType,
  isOldRangeType,
  stripOldRangePrefix,
} from './parseCompactDate';
// 自研数字输入框：模板是原生 input + 文本符号步进按钮，不依赖任何控件库；
// 常规受控数字框每按一次键就用 toFixed(precision) 重写 input.value，光标会被打回末尾。
import YlInputNumber from './inputNumber/YlInputNumber.vue';
import YlTableSwitch from './YlTableSwitch.vue';
import YlTableActions from './YlTableActions.vue';

const props = defineProps({
  row: { type: Object, default: () => ({}) },
  column: { type: Object, required: true },
  /** 行在原始数据中的下标（编辑/校验/选择用） */
  index: { type: Number, required: true },
  /** 行在显示序列中的下标（序号列用） */
  displayIndex: { type: Number, required: true },
});

const ctx = inject(TableContextKey)!;
const {
  tableFormModel,
  getNestedValue,
  applyFormat,
  getSelectOptions,
  resolveEditEvents,
  resolveActions,
  resolveDisabled,
  resolveSelectionDisabled,
  resolveNoWrap,
  resolveTooltip,
  isRowSelected,
  handleRowSelect,
  isRowExpanded,
  toggleExpand,
  onAct,
  getSlot,
  RenderWrapper,
  tooltipCloseSignal,
  getCellError,
  clearCellError,
} = ctx;

// 数据侧校验错误：整表/单行校验后，单元格按 行+字段 取自己的错误文案
const cellError = computed(() => (props.column.prop ? getCellError(props.row, props.column.prop) : undefined));
const clearEditError = () => {
  if (props.column.prop) clearCellError(props.row, props.column.prop);
};

const defaultDisplayValue = computed(() => {
  const value = getNestedValue(props.row, props.column.prop);
  const empty = value == null || (typeof value === 'string' && value.trim() === '');
  return empty ? (props.column.emptyText ?? '--') : value;
});

// 编辑态也提供完整文本；选择列通过formatter解析名称，避免提示内部ID。
const editTitle = computed(() => {
  const column = props.column;
  if (!props.row.__editable || !column.editProps || !resolveTooltip(column)) return undefined;
  if (typeof column.formatter === 'function') return String(column.formatter(props.row) ?? '');
  if (!column.editProps.as || column.editProps.as === 'input') {
    const value = getNestedValue(props.row, column.prop);
    return value == null ? undefined : String(value);
  }
  return undefined;
});
const needTooltip = computed(() => resolveNoWrap(props.column) && resolveTooltip(props.column));
// 自定义内容直接取当前 DOM 文本，避免调用业务 render 两次或提示上一行内容。
const setCustomTitle = (event: MouseEvent) => {
  const element = event.currentTarget as HTMLElement;
  element.removeAttribute('title');
  if (needTooltip.value) element.title = element.textContent?.trim() || '';
};
const { cellRef, tipRef, tipMounted, mountTip, unmountTip } = useTextTooltip(needTooltip);
watch(tooltipCloseSignal, unmountTip);
// 虚拟行复用、编辑切换或内容刷新时，旧文本的浮层不能跟随到新数据。
watch(() => [props.row, props.index, props.column, props.row.__editable,
  needTooltip.value ? (typeof props.column.formatter === 'function'
    ? props.column.formatter(props.row) : props.column.prop ? getNestedValue(props.row, props.column.prop) : null) : null], unmountTip);

// 下拉选项做一次归一化就缓存住。原来直接在 v-for 里调 getSelectOptions()，
// 那是个渲染期函数调用：单元格每次重渲染都会重新 map 出一整批新对象，
// 行数多(尤其配合虚拟滚动来回装卸行)时白白生成大量临时对象、还让下拉选项整批重建
const selectOptions = computed(() => getSelectOptions(props.column?.editProps?.options));

// 展示格式：dateFormat 优先，其次 format；自定义 pattern 由 applyFormat 解析
const displayFormat = computed(() => props.column.dateFormat || props.column.format);

/* ============================================================
   控件事件名适配
   ------------------------------------------------------------
   列配置里的 editProps.events 沿用旧版写法（'on-change' / 'on-open-change'），
   naive-ui 控件声明的是 change / update:show；模板的 v-on 对象语法会再给 key
   补 on 前缀，所以这里先还原成不带 on 的事件名再交给控件。
   YlInputNumber 自己仍然派发 'on-change' 这类旧事件名，单独用 rawEditEvents 绑定。
   ============================================================ */
const LEGACY_TO_NAIVE_EVENTS: Record<string, string> = {
  'on-change': 'change',
  'on-input': 'input',
  'on-focus': 'focus',
  'on-blur': 'blur',
  'on-clear': 'clear',
  'on-open-change': 'update:show',
  'on-create': 'create',
  'on-search': 'search',
};

const toNaiveEditEvents = (events: Record<string, (...args: any[]) => void>) => {
  const mapped: Record<string, (...args: any[]) => void> = {};
  Object.keys(events).forEach((name) => {
    let target = LEGACY_TO_NAIVE_EVENTS[name];
    if (!target) {
      if (name.startsWith('on-')) target = name.slice(3);
      else if (/^on[A-Z]/.test(name)) target = name.charAt(2).toLowerCase() + name.slice(3);
      else target = name;
    }
    mapped[target] = events[name];
  });
  return mapped;
};

const rawEditEvents = computed(() => resolveEditEvents(props.column, props.row, props.index));

// 数字编辑同样不改后端表示：原值是字符串就写回字符串，原值是数字就写回数字
const numberEditValue = computed<number | null>({
  get() {
    const value = props.column.prop ? getNestedValue(props.row, props.column.prop) : null;
    return value == null || value === '' ? null : Number(value);
  },
  set(value: number | null) {
    const rowData = tableFormModel.value.tableData[props.index];
    const prop = props.column.prop;
    if (!rowData || !prop) return;
    const previous = rowData[prop];
    rowData[prop] = typeof previous === 'string' ? (value == null ? '' : String(value)) : value;
  },
});
const naiveEditEvents = computed(() => toNaiveEditEvents(rawEditEvents.value));

/* ============================================================
   日期值换算
   ------------------------------------------------------------
   旧版 DatePicker / DateRangePicker 的 value 是 Date 或日期字符串，
   NDatePicker 只认毫秒时间戳；这里做双向换算，写回仍保持旧版的 Date 约定
   （区间为 [Date|null, Date|null]），这样 column.formatter / applyFormat /
   async-validator 的 type:'date' 规则都不用改。
   ============================================================ */
type NaiveDatePickerType =
  | 'date'
  | 'datetime'
  | 'daterange'
  | 'datetimerange'
  | 'month'
  | 'year'
  | 'quarter'
  | 'monthrange'
  | 'quarterrange'
  | 'yearrange'
  | 'week';

const NAIVE_DATE_PICKER_TYPES = new Set<NaiveDatePickerType>([
  'date', 'datetime', 'daterange', 'datetimerange', 'month', 'year',
  'quarter', 'monthrange', 'quarterrange', 'yearrange', 'week',
]);

const editOptions = computed<any>(() => props.column?.editProps?.options || {});

/** 旧版 type（含 old 前缀）→ NDatePicker 认识的 type；不认识的一律回退 date */
const singlePickerType = computed<NaiveDatePickerType>(() => {
  const rawType = editOptions.value?.type;
  const normalized = isOldRangeType(rawType) ? stripOldRangePrefix(rawType) : rawType;
  const type = typeof normalized === 'string' ? normalized.toLowerCase() : 'date';
  return NAIVE_DATE_PICKER_TYPES.has(type as NaiveDatePickerType) ? (type as NaiveDatePickerType) : 'date';
});

/** 新的两段式区间组件 → daterange / datetimerange */
const rangePickerType = computed<'daterange' | 'datetimerange'>(() =>
  resolveCompactDateType(editOptions.value?.type) === 'datetime' ? 'datetimerange' : 'daterange',
);

const isRangePicker = computed(() => isRangeType(singlePickerType.value));

const toTimestamp = (value: unknown): number | null => {
  if (value == null || value === '') return null;
  if (value instanceof Date) {
    const time = value.getTime();
    return Number.isNaN(time) ? null : time;
  }
  if (typeof value === 'number') return Number.isFinite(value) ? value : null;
  if (typeof value === 'string') {
    const text = value.trim();
    if (!text) return null;
    const time = new Date(text.includes('T') ? text : text.replace(/-/g, '/')).getTime();
    return Number.isNaN(time) ? null : time;
  }
  return null;
};

const currentDateValue = () => {
  const rowData = tableFormModel.value.tableData[props.index];
  return props.column.prop ? rowData?.[props.column.prop] : undefined;
};

/* ============================================================
   日期写回：不改变后端数据格式
   ------------------------------------------------------------
   NDatePicker 只认毫秒时间戳，但写回时保持该字段原来的表示：
   字符串仍是同样格式的字符串、数字仍是时间戳、Date 仍是 Date；
   原值为空时按选择器类型写字符串（后端最通用），不擅自改成 Date。
   ============================================================ */
const padDateNumber = (n: number) => String(n).padStart(2, '0');
type DateValueKind = 'string' | 'number' | 'date' | 'null';
const dateValueKind = (value: unknown): DateValueKind => {
  if (value instanceof Date) return 'date';
  if (typeof value === 'number') return 'number';
  if (typeof value === 'string' && value.trim() !== '') return 'string';
  return 'null';
};
const toModelDate = (ts: number | null, kind: DateValueKind, pickerType: string, original?: unknown): any => {
  if (ts == null) return null;
  if (kind === 'number') return ts;
  if (kind === 'date') return new Date(ts);
  const d = new Date(ts);
  const date = `${d.getFullYear()}-${padDateNumber(d.getMonth() + 1)}-${padDateNumber(d.getDate())}`;
  if (pickerType === 'month' || pickerType === 'monthrange') return date.slice(0, 7);
  if (pickerType === 'year' || pickerType === 'yearrange') return date.slice(0, 4);
  // 按原值的写法输出：ISO 用 T、普通字符串用空格，原来带秒才输出秒，原来带 Z 保留 Z。
  const sample = typeof original === 'string' ? original : '';
  const iso = sample.includes('T');
  const hasTime = pickerType.includes('datetime') || sample.includes(':');
  const withSeconds = pickerType.includes('datetime') || /:\d{2}:\d{2}/.test(sample);
  const time = `${padDateNumber(d.getHours())}:${padDateNumber(d.getMinutes())}${withSeconds ? `:${padDateNumber(d.getSeconds())}` : ''}`;
  let text = hasTime ? `${date}${iso ? 'T' : ' '}${time}` : date;
  if (sample.endsWith('Z')) text += 'Z';
  return text;
};

const datePickerValue = computed<number | [number, number] | null>({
  get(): number | [number, number] | null {
    const value = currentDateValue();
    if (isRangePicker.value) {
      const range = Array.isArray(value) ? value : [];
      const start = toTimestamp(range[0]);
      const end = toTimestamp(range[1]);
      return start === null || end === null ? null : [start, end];
    }
    return toTimestamp(value);
  },
  set(value: number | [number, number] | null): void {
    const rowData = tableFormModel.value.tableData[props.index];
    const prop = props.column.prop;
    if (!rowData || !prop) return;
    const pickerType = isRangePicker.value ? rangePickerType.value : singlePickerType.value;
    const previous = rowData[prop];
    if (isRangePicker.value) {
      const sample = Array.isArray(previous) ? previous.find((item) => item != null) : null;
      const kind = dateValueKind(sample);
      rowData[prop] = Array.isArray(value) && value.length === 2
        ? [toModelDate(value[0], kind, pickerType, Array.isArray(previous) ? previous[0] : previous), toModelDate(value[1], kind, pickerType, Array.isArray(previous) ? previous[1] : previous)]
        : [null, null];
      return;
    }
    const kind = dateValueKind(previous);
    // 非区间分支只可能是单个时间戳；显式收窄，避免把元组误传给 Date
    if (Array.isArray(value)) {
      rowData[prop] = null;
      return;
    }
    rowData[prop] = toModelDate(value, kind, pickerType, previous);
  },
});

// 旧版 DatePicker 对"19990101"/"19990101120000"这种无分隔符的紧凑写法解析不稳定。NDatePicker 没有
// 可用的 input 事件，这里监听其根元素捕获到的原生 input：挂在捕获阶段而不是等失焦，每敲一下键就尝试
// 解析一次，位数一凑够(8/12/14位)立刻识别成功，不用等切到下一个表单元素。解析逻辑跟 DynamicForm.vue
// 共用 ./parseCompactDate。
// 区间选择器内部是两个输入框，单个输入无法代表整个区间，直接跳过，避免把 [start,end] 覆盖成单值。
const handleDateInputFormat = (e: Event, rowIndex: number, prop?: string, optionsType?: unknown) => {
  if (!prop || isRangeType(optionsType)) return;
  const rowData = tableFormModel.value.tableData[rowIndex];
  if (!rowData) return;
  const target = e.target as HTMLInputElement | null;
  const date = parseCompactDate(target?.value, resolveCompactDateType(optionsType));
  if (date) {
    const previous = rowData[prop];
    const kind = dateValueKind(previous);
    rowData[prop] = toModelDate(date.getTime(), kind, singlePickerType.value, previous);
  }
};

/** 内联开关写值（Vue 3 模板里不能直接对 e.target.checked 赋值做类型收敛） */
const onSwitchChange = (event: Event, rowIndex: number, prop?: string) => {
  if (!prop) return;
  const rowData = tableFormModel.value.tableData[rowIndex];
  const target = event.target as HTMLInputElement | null;
  if (rowData && target) rowData[prop] = target.checked;
};

/* ============================================================
   只读图标
   ------------------------------------------------------------
   图标 type 是运行时字符串（如 md-checkmark-circle），这里按语义映射到
   @vicons/fa 组件，size/color 仍由外层 NIcon 承接。
   ============================================================ */
const ICON_RULES: Array<[RegExp, Component]> = [
  [/checkmark|check|success|done/i, Check],
  [/close|error|cancel|fail/i, Times],
  [/trash|delete/i, Trash],
  [/create|edit|compose|pencil/i, Edit],
  [/add|plus|new/i, Plus],
  [/remove|minus/i, Minus],
  [/arrow-down|chevron-down|caret-down/i, ChevronDown],
  [/arrow-forward|arrow-right|chevron-right|caret-right/i, ChevronRight],
  [/arrow-up|chevron-up|caret-up/i, ChevronUp],
  [/arrow-back|arrow-left|chevron-left|caret-left/i, ChevronLeft],
  [/more|ellipsis/i, EllipsisH],
];

const resolveIconComponent = (type: unknown): Component => {
  const name = typeof type === 'string' ? type : '';
  for (const [pattern, component] of ICON_RULES) {
    if (pattern.test(name)) return component;
  }
  return Circle;
};

/**
 * 自定义插槽出口：Vue 3 functional 组件，直接返回根组件对应具名 scoped slot 的 VNode，
 * 不额外包裹 DOM，也不受单根限制（保持与原 <slot> 一致的行为）。
 */
const SlotOutlet: FunctionalComponent<{ name: string; scope?: any }> = (slotProps) => {
  const fn = getSlot(slotProps.name);
  return fn ? fn(slotProps.scope) : null;
};
</script>

<style scoped src="./ylTable.css"></style>