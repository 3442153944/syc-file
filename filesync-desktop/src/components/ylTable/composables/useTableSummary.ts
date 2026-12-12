import { computed, type ComputedRef, type Ref } from 'vue';
import { getNestedValue } from '../helpers';

/**
 * 合计行值计算。
 * 优先用 summaryMethod 自定义；否则首列显示 sumText，对 prop 为数字字段的列自动求和。
 */
export function useTableSummary(
  props: any,
  renderColumns: Ref<any[]> | ComputedRef<any[]>,
) {
  const summaryResult = computed(() => {
    if (!props.showSummary || props.data.length === 0) return {};

    // 用户传了 summaryMethod，完全交给用户
    if (typeof props.summaryMethod === 'function') {
      return (
        props.summaryMethod({
          columns: renderColumns.value,
          data: props.data,
        }) || {}
      );
    }

    // 默认：首列文字列显示"合计"，其他数字列自动求和
    const result: Record<string, any> = {};
    renderColumns.value.forEach((col: any, index: number) => {
      // 跳过特殊列
      if (col.type === 'selection' || col.type === 'index' || col.type === '__expand') {
        result[col.prop || `_col_${index}`] = '';
        return;
      }

      // 首列普通数据列显示"合计"
      if (!col.prop) {
        result[`_col_${index}`] = '';
        return;
      }

      const values = props.data.map((row: any) => Number(getNestedValue(row, col.prop)));
      const isAllNumber = values.every((v: number) => !isNaN(v));

      if (isAllNumber) {
        const sum = values.reduce((a: number, b: number) => a + b, 0);
        // 按是否是整数决定精度
        result[col.prop] = Number.isInteger(sum) ? sum : sum.toFixed(2);
      } else {
        result[col.prop] = '';
      }
    });

    // 第一个非特殊列显示"合计"文字
    const firstDataCol = renderColumns.value.find(
      (c: any) => c.type !== 'selection' && c.type !== 'index' && c.type !== '__expand',
    );
    if (firstDataCol && !result[firstDataCol.prop]) {
      result[firstDataCol.prop || `_col_0`] = props.sumText;
    }

    return result;
  });

  /** 按 column 从合计结果里取值 */
  const getSummaryValue = (col: any, index: number) => {
    if (col.type === 'selection' || col.type === 'index' || col.type === '__expand') {
      return '';
    }
    const key = col.prop || `_col_${index}`;
    const val = summaryResult.value[key];
    return val ?? '';
  };

  return { getSummaryValue };
}
