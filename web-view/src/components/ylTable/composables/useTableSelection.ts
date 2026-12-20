import { ref, computed, watch, type ComputedRef, type Ref } from 'vue';
import { resolveSelectionDisabled } from '../helpers';

/**
 * 多选逻辑。
 * 关键修复：全选/半选/取消全选均只作用于「可选行」（跳过被 disabled 的行），
 * 禁用行保持其原有选中状态不受全选影响。
 */
export function useTableSelection(
  props: any,
  emit: (event: string, ...args: any[]) => void,
  renderColumns: Ref<any[]> | ComputedRef<any[]>,
) {
  const selectedRows = ref<any[]>([]);

  const selectionColumn = computed(() =>
    renderColumns.value.find((c: any) => c.type === 'selection'),
  );

  const isRowSelectable = (row: any): boolean =>
    !resolveSelectionDisabled(selectionColumn.value?.disabled, row);

  /** 当前数据里所有「可被选择」的行 */
  const selectableRows = computed(() => props.data.filter(isRowSelectable));

  const isRowSelected = (row: any) => selectedRows.value.includes(row);

  const isAllSelected = computed(
    () =>
      selectableRows.value.length > 0 &&
      selectableRows.value.every((r: any) => selectedRows.value.includes(r)),
  );

  const isIndeterminate = computed(() => {
    const picked = selectableRows.value.filter((r: any) =>
      selectedRows.value.includes(r),
    ).length;
    return picked > 0 && picked < selectableRows.value.length;
  });

  const emitSelectionChange = () => {
    const currentSelection = [...selectedRows.value];
    if (typeof props.onSelectionChange === 'function') {
      props.onSelectionChange(currentSelection);
    }
    emit('on-selection-change', currentSelection);
  };

  const handleSelectAll = (val: boolean) => {
    if (val) {
      // 追加所有可选行，保留已选（含禁用但已选）的行
      const setData = new Set(selectedRows.value);
      selectableRows.value.forEach((r: any) => setData.add(r));
      selectedRows.value = [...setData];
    } else {
      // 仅移除可选行，禁用但已选的行保持不动
      const removable = new Set(selectableRows.value);
      selectedRows.value = selectedRows.value.filter((r: any) => !removable.has(r));
    }
    emitSelectionChange();
  };

  const handleRowSelect = (row: any, val: boolean) => {
    if (val) {
      if (!selectedRows.value.includes(row)) selectedRows.value.push(row);
    } else {
      selectedRows.value = selectedRows.value.filter((item: any) => item !== row);
    }
    emitSelectionChange();
  };

  const setSelectionByKeys = (keys: (string | number)[]) => {
    selectedRows.value = props.data.filter((r: any) => keys.includes(r[props.rowKey]));
    emitSelectionChange();
  };

  // 数据源变化时清空选中
  watch(
    () => props.data,
    () => {
      selectedRows.value = [];
    },
    { deep: false },
  );

  return {
    selectedRows,
    isAllSelected,
    isIndeterminate,
    isRowSelected,
    handleSelectAll,
    handleRowSelect,
    setSelectionByKeys,
    emitSelectionChange,
  };
}
