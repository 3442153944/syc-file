import { computed, type ComputedRef, type Ref } from 'vue';
import { calcAutoColumnWidth, resolveActions } from '../helpers';

export interface HeaderCell {
  col: any;
  colspan: number;
  rowspan: number;
  key: string;
}

/**
 * 列计算（支持多级表头 / 列宽拖拽覆盖 / 固定列 sticky）：
 * - 过滤 visible === false 的列
 * - 启用展开特性时自动在最前面插入展开箭头列（左固定）
 * - 递归展开列树，得到「叶子列」= 真正的数据列（tbody/colgroup/排序/合计都用它）
 * - 构建 headerRows：多行表头，父级 colspan、叶子 rowspan
 * - 为可交互叶子列生成 slotKey
 * - 应用列宽拖拽覆盖，再计算左/右固定列 sticky 偏移量与阴影标记
 */
export function useTableColumns(
  props: any,
  hasExpand: Ref<boolean> | ComputedRef<boolean>,
  columnWidths: Ref<Record<string, number>>,
  containerWidth: Ref<number>,
  actionWidths?: Ref<Record<string, number>>,
) {
  const columnModel = computed(() => {
    const roots = props.columns
      .filter((col: any) => col.visible !== false)
      .map((c: any) => ({ ...c }));

    // 启用展开特性时，自动在最前面插一个展开箭头列（左固定）
    if (hasExpand.value) {
      roots.unshift({
        type: '__expand',
        width: 40,
        align: 'center',
        fixed: 'left',
        __isExpandCol: true,
      } as any);
    }

    // 计算表头最大深度
    const maxDepth = (cols: any[]): number => {
      let d = 1;
      cols.forEach((c) => {
        const children = (c.children || []).filter((ch: any) => ch.visible !== false);
        if (children.length) d = Math.max(d, 1 + maxDepth(children));
      });
      return d;
    };
    const depth = maxDepth(roots);

    const headerRows: HeaderCell[][] = Array.from({ length: depth }, () => []);
    const leaves: any[] = [];

    // 递归：填充 headerRows，收集叶子列，记录每个节点覆盖的叶子区间
    const walk = (col: any, level: number, keyPath: string): number => {
      col._key = col.prop || col.type || keyPath;
      const children = (col.children || []).filter((ch: any) => ch.visible !== false);
      if (children.length) {
        col._leafStart = leaves.length;
        let colspan = 0;
        children.forEach((ch: any, ci: number) => {
          colspan += walk({ ...ch }, level + 1, `${keyPath}-${ci}`);
        });
        col._leafEnd = leaves.length - 1;
        headerRows[level].push({ col, colspan, rowspan: 1, key: col._key });
        return colspan;
      }
      // 开了 autoColumnWidth 的表，叶子列没显式传 width/minWidth 时才自动按 label 估算宽度——
      // 外部传了 width 或 minWidth 说明业务代码自己有想法(比如靠内容撑开的疫苗名称列)，不能覆盖
      if (props.autoColumnWidth && col.width == null && col.minWidth == null) {
        col.width = calcAutoColumnWidth(col.label);
      }
      col._colIndex = leaves.length;
      leaves.push(col);
      headerRows[level].push({ col, colspan: 1, rowspan: depth - level, key: col._key });
      return 1;
    };
    roots.forEach((c: any, i: number) => walk(c, 0, `c${i}`));

    // 可交互叶子列生成 slotKey
    leaves.forEach((col) => {
      if (col.editProps || col.render || col.format || col.actions || col.customSlot) {
        col.slotKey = col.prop || `action_${Math.random().toString(36).slice(2, 11)}`;
      }
    });

    // 应用列宽拖拽覆盖（在计算 sticky 之前，保证偏移量正确）
    leaves.forEach((col) => {
      const w = columnWidths.value[col._key];
      if (w != null) col.width = w;
    });

    // ============ 操作列动态宽度（治"固定宽按最多按钮预留、少按钮行显大片空白"） ============
    // 声明了 actions 的列：按当前数据逐行算「实际可见按钮」需要的宽度，取最大行。
    // 显式 width 交给操作区按实际空间折叠；未指定宽度时继续自动测宽。
    // 空数据时不产出动态宽，回退 width/minWidth 兜底；列宽被用户拖拽过的尊重拖拽值。
    leaves.forEach((col: any) => {
      if (!col.actions || col.width != null || columnWidths.value[col._key] != null) return;
      // 渲染实测值优先（像素级：按钮组实宽+左右各18，保证左右空白对称）
      const measured = actionWidths && actionWidths.value ? actionWidths.value[col._key] : null;
      if (measured != null) { col._dynWidth = measured; return; }
      let maxNeed = 0;
      const rows: any[] = props.data || [];
      rows.forEach((row, idx) => {
        let acts: any;
        try { acts = resolveActions(col.actions, row, idx); } catch (e) { return; }
        if (!Array.isArray(acts)) return;
        const vis = acts.filter((a: any) => a && a.visible !== false);
        if (!vis.length) return;
        let w = 0;
        vis.forEach((a: any) => {
          let tw = 0;
          for (const ch of String(a.label || '')) tw += /[\u4e00-\u9fa5]/.test(ch) ? 12 : 7;
          // 每按钮 = padding/边框 24 + 文字宽；带嵌套「更多」再 +16 箭头位
          w += 24 + tw + (Array.isArray(a.actions) && a.actions.length ? 16 : 0);
        });
        // 按钮间距 gap 5 ×(n-1) + 单元格左右 padding 36 + 余量 10
        w += 5 * (vis.length - 1) + 46;
        maxNeed = Math.max(maxNeed, w);
      });
      if (maxNeed > 0) col._dynWidth = Math.ceil(maxNeed / 10) * 10;
    });

    // ============ 宽屏余量分配（治"操作列大片空白"的根） ============
    // table-layout:fixed + width:100% 下，列宽总和 < 容器宽时，浏览器会把余量
    // **等比摊给所有列**——定宽列也跟着变胖（实测 240px 的操作列在 1650 宽容器里被拉到 353px）。
    // 这里接管分配：余量只按 minWidth 比例摊给「只声明了 minWidth 的普通数据列」，
    // 显式 width 的列保持声明宽度；操作列（actions 列）即使只写了 minWidth 也保持原宽不参与摊派。
    // 存在 width/minWidth 都没声明的列时不做接管（那类列本来就靠浏览器 auto 平分，两套分配会打架）。
    {
      const fixedCols = leaves.filter((c: any) => c.width != null || c.actions != null);
      const flexCols = leaves.filter((c: any) => c.width == null && c.minWidth != null && c.actions == null);
      const autoCols = leaves.filter((c: any) => c.width == null && c.minWidth == null);
      const cw = Number(containerWidth.value) || 0;
      if (cw > 0 && flexCols.length && !autoCols.length) {
        const fixedTotal = fixedCols.reduce((s, c: any) => s + Number(c._dynWidth || c.width || c.minWidth || 0), 0);
        const weightTotal = flexCols.reduce((s, c: any) => s + Number(c.minWidth || 0), 0);
        const slack = cw - fixedTotal - weightTotal;
        if (slack > 0 && weightTotal > 0) {
          let assigned = 0;
          flexCols.forEach((c: any, i: number) => {
            // 最后一列吃掉取整误差，保证列宽总和精确等于容器宽（否则浏览器又会微拉伸）
            const add = i === flexCols.length - 1
              ? slack - assigned
              : Math.floor((slack * Number(c.minWidth || 0)) / weightTotal);
            assigned += add;
            c._flexWidth = Number(c.minWidth || 0) + add;
          });
        }
      }
    }

    const colWidth = (col: any) => Number(col._dynWidth) || Number(col._flexWidth) || Number(col.width) || Number(col.minWidth) || 0;

    // 左侧固定偏移量
    const leftCols = leaves.filter((c) => c.fixed === 'left' || c.fixed === true);
    let currentLeft = 0;
    leftCols.forEach((col, index) => {
      col._stickyLeft = currentLeft;
      currentLeft += colWidth(col);
      col._isLastLeftFixed = index === leftCols.length - 1;
    });

    // 右侧固定偏移量（从右往左）
    const rightCols = leaves.filter((c) => c.fixed === 'right');
    let currentRight = 0;
    for (let i = rightCols.length - 1; i >= 0; i--) {
      const col = rightCols[i];
      col._stickyRight = currentRight;
      currentRight += colWidth(col);
      col._isFirstRightFixed = i === 0;
    }

    // 表头父级分组的 sticky（best-effort：取其叶子区间的首/尾叶子偏移）
    headerRows.forEach((rowCells) => {
      rowCells.forEach((cell) => {
        const col = cell.col;
        if (col._leafStart === undefined) return; // 叶子已在上面处理
        if (col.fixed === 'left' || col.fixed === true) {
          col._stickyLeft = leaves[col._leafStart]?._stickyLeft;
        } else if (col.fixed === 'right') {
          col._stickyRight = leaves[col._leafEnd]?._stickyRight;
        }
      });
    });

    return { leaves, headerRows, depth };
  });

  /** 叶子列 = 真正的数据列 */
  const renderColumns = computed<any[]>(() => columnModel.value.leaves);
  /** 多级表头行 */
  const headerRows = computed<HeaderCell[][]>(() => columnModel.value.headerRows);
  const headerDepth = computed<number>(() => columnModel.value.depth);

  return { renderColumns, headerRows, headerDepth };
}
