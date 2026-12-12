<template>
  <div class="yl-table mt-subtable" :aria-busy="loading">
    <!-- 原 v-loading 指令自带遮罩与定位；naive-ui 的 NSpin 没有这层能力，
         所以外面套一层定位容器复刻同样的居中遮罩（含原先的半透明白底），尺寸仍交给 NSpin 的 size -->
    <div v-if="loading" class="yl-table-loading" style="position: absolute; inset: 0; z-index: 30; display: flex; align-items: center; justify-content: center; background: color-mix(in srgb, var(--color-surface) 90%, transparent);">
      <NSpin size="large" />
    </div>
    <div class="yl-table-content">
      <!-- 原 Form 容器 → NForm：只保留表单容器角色（model / class / DOM 层级）。
           行内校验控件（YlTableCell 里的 FormItem）已按 naive-ui 约定换成普通 div，不再注册表单控件，
           校验统一走 useTableValidate 的数据侧校验（见下方 validate 系列方法），不依赖表单注册 -->
      <NForm
          ref="formRef"
          :label-width="0"
          :model="tableFormModel"
          class="yl-table-form"
          :class="{ 'yl-table-form-hide-error-tip': !showErrorTip }"
      >
        <div :style="{ maxHeight: height ? `${height}px` : 'auto' }" class="yl-table-wrapper" @mouseleave="bumpTooltipClose" @scroll.passive="bumpTooltipClose">
          <table class="yl-table-inner" :class="{ 'yl-table-inner-border': border }">

            <colgroup>
              <col
                  v-for="(col, i) in renderColumns"
                  :key="`col-${col.prop || col.type || i}`"
                  :width="col.width || col.minWidth || ''"
              />
            </colgroup>

            <thead v-if="!hideHeader" class="yl-table-thead">
            <tr>
              <th
                  v-for="(col, i) in renderColumns"
                  :key="`th-${col.prop || col.type || i}`"
                  class="yl-table-th"
                  :class="[`yl-table-column-${col.headerAlign || col.align || 'left'}`, col.className]"
              >
                <YlTableHeaderCell :column="col" />
              </th>
            </tr>
            </thead>

            <tbody v-if="data.length > 0" class="yl-table-tbody">
            <tr
                v-for="(row, index) in (data as any[])"
                :key="`row-${index}`"
                class="yl-table-row"
                :class="[typeof rowClassName === 'function' ? rowClassName(row, index) : rowClassName]"
                @click="handleRowClick(row, index)"
                @dblclick="handleRowDblclick(row, index)"
            >
              <td
                  v-for="(col, i) in renderColumns"
                  :key="`td-${index}-${col.prop || col.type || i}`"
                  class="yl-table-td"
                  :class="[`yl-table-column-${col.align || 'left'}`, col.className, resolveCellClassName(row, col, index, i) || '']"
              >
                <YlTableCell :row="row" :column="col" :index="index" :display-index="index" />
              </td>
            </tr>
            </tbody>

            <tbody v-else class="yl-table-tbody">
            <tr>
              <td :colspan="renderColumns.length" class="yl-table-empty">
                {{ emptyText }}
              </td>
            </tr>
            </tbody>

          </table>
        </div>
      </NForm>
    </div>
  </div>
</template>

<script lang="ts" setup>
import { ref, computed, provide, useSlots } from 'vue';
// naive-ui 控件（本文件只用到表单容器与加载这两类，其余交互在单元格组件里）
import { NForm, NSpin } from 'naive-ui';
import type { FormInst } from 'naive-ui';
import YlTableCell from './YlTableCell.vue';
import YlTableHeaderCell from './YlTableHeaderCell.vue';
import { RenderWrapper } from './RenderWrapper';
import { TableContextKey } from './context';
import {
  getNestedValue,
  applyFormat,
  getEditRules,
  getSelectOptions,
  resolveEditEvents,
  resolveActions,
  resolveDisabled,
  resolveSelectionDisabled,
} from './helpers';
import { useTableValidate } from './composables/useTableValidate';
import { useTableSelection } from './composables/useTableSelection';

// 子表(展开行「非接管状态」用的表)。结构上直接复用父表 YlTable(editTable.vue) 的 YlTableCell /
// YlTableHeaderCell / helpers / useTableSelection，跟父表共享同一套单元格渲染逻辑和样式(yl-table-*
// class + ylTable.css)，父表以后再更新单元格渲染，子表自动跟着变，不用再手动搬一遍。
// 不支持：排序 / 列宽拖拽 / 合并单元格 / 合计行 / 分页 / 多级表头 —— 展开行场景目前用不上，
// 真需要再加。
const props = defineProps({
  data: { type: Array, default: () => [] },
  columns: { type: Array, default: () => [] },
  loading: { type: Boolean, default: false },
  stripe: { type: Boolean, default: true },
  border: { type: Boolean, default: true },
  height: { type: [Number, String], default: undefined },
  emptyText: { type: String, default: '暂无数据' },
  rowClassName: { type: [String, Function], default: undefined },
  onRowClick: { type: Function, default: () => {} },
  onRowDblclick: { type: Function, default: () => {} },
  onSelectionChange: { type: Function, default: () => {} },
  onAct: { type: Function, default: () => {} },
  showErrorTip: { type: Boolean, default: false },
  headerAlign: { type: String, default: 'center' },
  hideHeader: { type: Boolean, default: false },
  /** row 的唯一键字段，setSelectionByKeys 用，默认 'id'，跟父表保持一致 */
  rowKey: { type: String, default: 'id' },
  /** 单元格 className，签名同父表: ({ row, column, rowIndex, columnIndex }) => string */
  cellClassName: { type: Function, default: undefined },
  /** 整表不换行开关，跟父表 noWrap 语义一致 */
  noWrap: { type: Boolean, default: true },
  /** 不换行时是否显示 tooltip，跟父表 noWrapTooltip 语义一致 */
  noWrapTooltip: { type: Boolean, default: true },
});

const emit = defineEmits(['on-selection-change', 'on-row-click', 'on-row-dblclick']);

type TableFormRef = FormInst | null;
const formRef = ref<TableFormRef>(null);

const tableFormModel = computed(() => ({ tableData: props.data }));

const renderColumns = computed(() =>
  props.columns.filter((col: any) => col.visible !== false).map((col: any) => ({ ...col })),
);

const {
  selectedRows,
  isAllSelected,
  isIndeterminate,
  isRowSelected,
  handleSelectAll,
  handleRowSelect,
  setSelectionByKeys,
} = useTableSelection(props, emit as any, renderColumns);

const resolveCellClassName = (row: any, col: any, rowIndex: number, columnIndex: number): string => {
  const classes: string[] = [];
  // 表格级别 cellClassName
  const cn = props.cellClassName;
  if (cn) {
    if (typeof cn === 'function') {
      const result = cn({ row, column: col, rowIndex, columnIndex });
      if (result) classes.push(result);
    } else {
      classes.push(String(cn));
    }
  }
  // 列级别 cellClassName
  const colCn = (col as any).cellClassName;
  if (colCn) {
    if (typeof colCn === 'function') {
      const result = colCn(row);
      if (result) classes.push(result);
    } else {
      classes.push(String(colCn));
    }
  }
  return classes.join(' ');
};

const resolveNoWrap = (col: any): boolean => {
  if (col.noWrap !== undefined) return !!col.noWrap;
  return props.noWrap;
};

const resolveTooltip = (col: any): boolean => {
  if (col.tooltip !== undefined) return !!col.tooltip;
  return props.noWrapTooltip;
};

const handleRowClick = (row: any, index: number) => {
  props.onRowClick(row, index);
  emit('on-row-click', row, index);
};

const handleRowDblclick = (row: any, index: number) => {
  props.onRowDblclick(row, index);
  emit('on-row-dblclick', row, index);
};

// 子表不支持嵌套展开/排序，这两块给 YlTableCell / YlTableHeaderCell 提供无操作兜底即可
const sortState = ref({ prop: '', order: null as 'asc' | 'desc' | null });

// 气泡兜底关闭信号，跟父表 editTable.vue 同款处理，见那边的注释
const tooltipCloseSignal = ref(0);
const bumpTooltipClose = () => {
  tooltipCloseSignal.value++;
};

const slots = useSlots();
// 父表 context 里一直有 resolveEditEvents，子表这份早先漏了；YlTableCell 会把它解构出来给可编辑
// 单元格绑 input/change 事件，缺了会让展开行里的可编辑列在渲染时就报错，这里补齐，与父表/context.ts 对齐
provide(TableContextKey, {
  tableFormModel,
  getNestedValue,
  applyFormat,
  getEditRules,
  getSelectOptions,
  resolveEditEvents,
  resolveActions,
  resolveDisabled,
  resolveSelectionDisabled,
  resolveNoWrap,
  resolveTooltip,
  // 子表没有独立校验，给单元格无操作兜底
  getCellError: () => undefined,
  clearCellError: () => {},
  isAllSelected,
  isIndeterminate,
  handleSelectAll,
  isRowSelected,
  handleRowSelect,
  isRowExpanded: () => false,
  toggleExpand: () => {},
  sortState,
  toggleSort: () => {},
  headerAlign: computed(() => props.headerAlign),
  onAct: (btn: any, row: any) => props.onAct(btn, row),
  getSlot: (name: string) => slots[name],
  RenderWrapper,
  tooltipCloseSignal,
});

// ========================
// 校验
// ========================
// 表单容器换成了 NForm，但行内校验控件（YlTableCell 里的 FormItem）已按 naive-ui 约定换成普通 div，
// 不再往 NForm 注册，NForm.validate() 只会返回"全部通过"；所以跟父表一样，判定统一走
// useTableValidate 的数据侧全量校验：按列规则(column.rules || getEditRules(column))对 props.data
// 全量跑一遍，没渲染/没注册的行照样查得到。见 composables/useTableValidate.ts
const { validateRowsData } = useTableValidate(props, renderColumns);

const resetValidation = () => {
  // 表单项已不在 NForm 注册链路上，数据侧校验本身没有"已校验态"可清，
  // 这里只保留 NForm 的清理调用，维持原 API 语义
  formRef.value?.restoreValidation();
};

defineExpose({
  // 行内 FormItem 已换成普通 div、不再注册到 NForm，validate() 只会返回"全部通过"，判定改走数据侧
  validate: (): Promise<boolean> => validateRowsData().then((errors) => errors.length === 0),
  // 原来直接转发 Form.validateField(prop)；没有注册的表单项后，
  // 这里把 `tableData.<行下标>.<字段>` 解析出行下标，用数据侧规则校验该行对应字段
  validateField: (prop: string) => {
    const matched = /^tableData\.(\d+)\.(.+)$/.exec(prop);
    if (!matched) return Promise.resolve(true);
    const index = Number(matched[1]);
    const field = matched[2];
    return validateRowsData([index]).then((errors) => errors.every((e) => e.prop !== field));
  },
  clearValidate: () => formRef.value?.restoreValidation(),
  resetValidation,
  toggleAllSelection: () => handleSelectAll(!isAllSelected.value),
  clearSelection: () => handleSelectAll(false),
  getSelection: () => [...selectedRows.value],
  setSelectionByKeys,
});
</script>

<style scoped src="./ylTable.css"></style>
