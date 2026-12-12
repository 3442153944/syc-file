import { computed, type ComputedRef, type Ref } from 'vue';

interface Span { rowspan: number; colspan: number }

/**
 * 合并单元格（span-method）。
 * props.spanMethod({ row, column, rowIndex, columnIndex }) 返回：
 *   - { rowspan, colspan } 或 [rowspan, colspan]
 *   - rowspan/colspan 为 0 表示该格被合并、不渲染
 * rowIndex 为显示序（displayRows 下标），columnIndex 为叶子列下标。
 */
export function useTableSpan(
  props: any,
  displayRows: Ref<Array<{ row: any; index: number }>> | ComputedRef<Array<{ row: any; index: number }>>,
  renderColumns: Ref<any[]> | ComputedRef<any[]>,
) {
  const normalize = (raw: any): Span => {
    if (Array.isArray(raw)) return { rowspan: raw[0] ?? 1, colspan: raw[1] ?? 1 };
    if (raw && typeof raw === 'object') {
      return { rowspan: raw.rowspan ?? 1, colspan: raw.colspan ?? 1 };
    }
    return { rowspan: 1, colspan: 1 };
  };

  const spanInfo = computed(() => {
    const spans = new Map<string, Span>();
    const hidden = new Set<string>();
    if (typeof props.spanMethod !== 'function') return { spans, hidden };

    const rows = displayRows.value;
    const cols = renderColumns.value;
    rows.forEach(({ row }, rIdx) => {
      cols.forEach((col, cIdx) => {
        const key = `${rIdx}:${cIdx}`;
        if (hidden.has(key)) return;
        const span = normalize(
          props.spanMethod({ row, column: col, rowIndex: rIdx, columnIndex: cIdx }),
        );
        spans.set(key, span);
        if (span.rowspan < 1 || span.colspan < 1) {
          hidden.add(key);
          return;
        }
        // 标记被本格覆盖的其它格为隐藏
        for (let dr = 0; dr < span.rowspan; dr++) {
          for (let dc = 0; dc < span.colspan; dc++) {
            if (dr === 0 && dc === 0) continue;
            hidden.add(`${rIdx + dr}:${cIdx + dc}`);
          }
        }
      });
    });
    return { spans, hidden };
  });

  /** 绝大多数表都不合并单元格，这时候整套逻辑短路掉 */
  const hasSpan = computed(() => typeof props.spanMethod === 'function');

  // 没有 spanMethod 时复用同一个对象：模板里每个单元格都要绑 rowspan/colspan，
  // 每次都新建 { rowspan: 1, colspan: 1 } 等于每渲染一次就产生"行数 × 列数"个临时对象
  const NO_SPAN: Span = { rowspan: 1, colspan: 1 };

  const getSpan = (rowIndex: number, colIndex: number): Span => {
    // 短路：不合并时连模板字符串拼接和 Map 查询都不做。
    // 这两个函数在模板里是每个单元格调 3 次(rowspan/colspan/isCellHidden)，
    // 一屏十几行十几列就是好几百次字符串拼接 + Map 查询，纯属白烧
    if (!hasSpan.value) return NO_SPAN;
    return spanInfo.value.spans.get(`${rowIndex}:${colIndex}`) || NO_SPAN;
  };

  const isCellHidden = (rowIndex: number, colIndex: number): boolean => {
    if (!hasSpan.value) return false;
    return spanInfo.value.hidden.has(`${rowIndex}:${colIndex}`);
  };

  return { getSpan, isCellHidden };
}
