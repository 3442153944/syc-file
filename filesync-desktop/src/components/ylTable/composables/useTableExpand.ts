import { ref, computed } from 'vue';

/** 展开行逻辑（受控优先，未传 expandedKeys 时使用内部状态） */
export function useTableExpand(
  props: any,
  emit: (event: string, ...args: any[]) => void,
) {
  /** 是否启用了展开特性 */
  const hasExpand = computed(() => !!(props.expandRender || props.expandConfig));

  /** 内部展开状态 */
  const innerExpandedKeys = ref<any[]>([]);

  /** 受控优先，没传就走内部 */
  const currentExpandedKeys = computed<any[]>(() =>
    props.expandedKeys && props.expandedKeys.length
      ? (props.expandedKeys as any[])
      : innerExpandedKeys.value,
  );

  const isRowExpanded = (row: any) => {
    const key = row?.[props.rowKey];
    if (key === undefined || key === null) return false;
    return currentExpandedKeys.value.includes(key);
  };

  const toggleExpand = (row: any) => {
    const key = row?.[props.rowKey];
    if (key === undefined || key === null) return;
    const current = [...currentExpandedKeys.value];
    const idx = current.indexOf(key);
    if (idx > -1) current.splice(idx, 1);
    else current.push(key);
    innerExpandedKeys.value = current;
    emit('on-expand-change', current, row);
  };

  const expandRow = (row: any) => {
    if (!isRowExpanded(row)) toggleExpand(row);
  };

  const collapseRow = (row: any) => {
    if (isRowExpanded(row)) toggleExpand(row);
  };

  const expandAll = () => {
    innerExpandedKeys.value = props.data
      .map((r: any) => r?.[props.rowKey])
      .filter((k: any) => k !== undefined && k !== null);
  };

  const collapseAll = () => {
    innerExpandedKeys.value = [];
  };

  /** 解析展开标题 */
  const resolveExpandTitle = (row: any) => {
    const t: any = props.expandConfig?.title;
    if (typeof t === 'function') return t(row);
    return t;
  };

  return {
    hasExpand,
    isRowExpanded,
    toggleExpand,
    expandRow,
    collapseRow,
    expandAll,
    collapseAll,
    resolveExpandTitle,
  };
}
