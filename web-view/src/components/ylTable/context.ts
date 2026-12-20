import type { ComputedRef, InjectionKey, Ref } from 'vue';
import type { SortState } from './composables/useTableSort';

/**
 * 表格内部注入上下文。
 * 仅供 editTable.vue 与其叶子子组件（YlTableCell / YlTableHeaderCell）之间共享服务，
 * 避免逐层 prop 透传（prop-drilling）。不对外暴露。
 * 约定：随单元格变化的数据（row / column / index）走子组件 props，
 *       稳定的服务（helpers / 状态 / 回调）走本 context。
 */
export interface TableContext {
  // 表单模型（校验路径基石）
  tableFormModel: ComputedRef<{ tableData: any[] }>;

  // 纯函数 helpers
  getNestedValue: (obj: any, path: string) => any;
  applyFormat: (formatType: string, value: any) => any;
  getEditRules: (col: any) => any[];
  getSelectOptions: (options: any) => Array<{ label: string; value: any }>;
  resolveEditEvents: (column: any, row: any, index: number) => Record<string, (...args: any[]) => void>;
  resolveActions: (actions: any, row: any, index: number) => any[];
  resolveDisabled: (disabled: any, row: any) => boolean;
  resolveSelectionDisabled: (disabled: any, row: any) => boolean;
  resolveNoWrap: (col: any) => boolean;
  resolveTooltip: (col: any) => boolean;

  // 校验
  getCellError: (row: any, prop: string) => string | undefined;
  clearCellError: (row: any, prop: string) => void;

  // 选择
  isAllSelected: ComputedRef<boolean>;
  isIndeterminate: ComputedRef<boolean>;
  handleSelectAll: (val: boolean) => void;
  isRowSelected: (row: any) => boolean;
  handleRowSelect: (row: any, val: boolean) => void;

  // 展开
  isRowExpanded: (row: any) => boolean;
  toggleExpand: (row: any) => void;

  // 排序
  sortState: Ref<SortState>;
  toggleSort: (col: any) => void;

  // 表头全局对齐
  headerAlign: ComputedRef<string>;

  // 行操作回调
  onAct: (btn: any, row: any) => void;

  // 具名插槽（自定义列插槽）访问器
  getSlot: (name: string) => ((scope: any) => any) | undefined;

  // Vue 2.7 兼容的 render 包装组件
  RenderWrapper: any;

  /**
   * "把所有单元格气泡强制关一遍"的信号：每次滚动(rAF 节流过)、或鼠标离开表格的滚动区，
   * 这个值就会 +1。单元格气泡靠鼠标进入/离开单元格自己关，但滚动经常会把内容从鼠标底下
   * 挪走而不产生真正的 mousemove(尤其是滚动比鼠标移动快的时候)，导致浏览器压根没派发
   * mouseleave；鼠标离开整个表格区域时同理可能跳过中间那个单元格的 mouseleave。
   * 单靠单元格自己那套 hover 监听兜不住这两种情况，所以再加一道靠 scroll/mouseleave
   * 触发的全局兜底，见 YlTableCell.vue 里对它的 watch。
   */
  tooltipCloseSignal: Ref<number>;
}

export const TableContextKey: InjectionKey<TableContext> = Symbol('YlTableContext');
