import { ref, computed } from 'vue';
import { getNestedValue, defaultSortCompare } from '../helpers';

export type SortOrder = 'asc' | 'desc' | null;

export interface SortState {
  prop: string;
  order: SortOrder;
}

/**
 * 列排序：
 * - col.sortable === true      内部客户端排序
 * - col.sortable === 'custom'  仅派发 on-sort-change，由父组件负责重排 data
 * 排序依据（默认取 col.prop 的值，可自定义）：
 * - col.sortBy: string             按指定字段取值
 * - col.sortBy: (row) => any       按自定义取值函数
 * - col.sortMethod: (a, b) => num  完全自定义比较器（优先级最高）
 *
 * 返回 displayRows：[{ row, index }]，index 为 row 在原始 props.data 中的下标，
 * 供模板以 `v-for="({ row, index }, viewIndex) in displayRows"` 使用，
 * 从而在排序后仍保持编辑/校验路径 `tableData.${index}` 指向真实数据下标。
 */
export function useTableSort(props: any, emit: (event: string, ...args: any[]) => void) {
  const sortState = ref<SortState>({
    prop: props.defaultSort?.prop || '',
    order: (props.defaultSort?.order as SortOrder) || null,
  });

  const findColumn = (prop: string) =>
    props.columns.find((c: any) => c.prop === prop);

  const emitSortChange = () => {
    const col = findColumn(sortState.value.prop);
    const payload = {
      prop: sortState.value.prop,
      order: sortState.value.order,
      column: col || null,
    };
    if (typeof props.onSortChange === 'function') props.onSortChange(payload);
    emit('on-sort-change', payload);
  };

  /** 点击表头：同列按 asc → desc → 无 循环，切列则从 asc 开始 */
  const toggleSort = (col: any) => {
    const prop = col?.prop;
    if (!prop || !col.sortable) return;

    if (sortState.value.prop !== prop) {
      sortState.value = { prop, order: 'asc' };
    } else {
      const nextOrder: SortOrder =
        sortState.value.order === 'asc' ? 'desc'
          : sortState.value.order === 'desc' ? null
            : 'asc';
      sortState.value = { prop: nextOrder ? prop : '', order: nextOrder };
    }
    emitSortChange();
  };

  /** 供外部/程序化设置排序 */
  const setSort = (prop: string, order: SortOrder) => {
    sortState.value = { prop: order ? prop : '', order };
    emitSortChange();
  };

  const clearSort = () => {
    sortState.value = { prop: '', order: null };
    emitSortChange();
  };

  const getSortValue = (col: any, row: any) => {
    if (typeof col?.sortBy === 'function') return col.sortBy(row);
    if (typeof col?.sortBy === 'string') return getNestedValue(row, col.sortBy);
    return getNestedValue(row, col?.prop);
  };

  const displayRows = computed<Array<{ row: any; index: number }>>(() => {
    const base = props.data.map((row: any, index: number) => ({ row, index }));

    const { prop, order } = sortState.value;
    if (!prop || !order) return base;

    const col = findColumn(prop);
    // custom 模式交由父组件排序，内部不动
    if (!col || col.sortable === 'custom') return base;

    const factor = order === 'asc' ? 1 : -1;
    return [...base].sort((x, y) => {
      const r = typeof col.sortMethod === 'function'
        ? col.sortMethod(x.row, y.row)
        : defaultSortCompare(getSortValue(col, x.row), getSortValue(col, y.row));
      return r * factor;
    });
  });

  return { sortState, toggleSort, setSort, clearSort, displayRows };
}
