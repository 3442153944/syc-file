import { onBeforeUnmount, ref } from 'vue';

/** 拖动时只移动参考线，结束后一次更新列宽，避免持续重排编辑表格。 */
export function useColumnResize(props: any, getColumns: () => Array<{ _key: string; actions?: unknown }>) {
  const columnWidths = ref<Record<string, number>>({});
  let cancelResize: (() => void) | undefined;

  const isResizable = (col: any): boolean => {
    if (!col) return false;
    if (col.type === 'selection' || col.type === 'index' || col.type === '__expand') return false;
    if (col.children && col.children.length) return false;
    if (col.resizable !== undefined) return !!col.resizable;
    return props.resizable !== false;
  };

  const onResizeStart = (e: MouseEvent, col: any) => {
    if (e.button !== 0 || !isResizable(col)) return;
    cancelResize?.();
    const th = (e.target as HTMLElement)?.closest('th');
    if (!th) return;

    const rect = th.getBoundingClientRect();
    const wrapperRect = (th.closest('.yl-table-wrapper') || th).getBoundingClientRect();
    const startWidth = rect.width;
    // 保留实际列宽：拉宽不挤压其他列，缩窄时主动分配释放的空间。
    const widthsAtStart: Record<string, number> = {};
    const table = th.closest('table');
    const colElements = table?.querySelectorAll<HTMLTableColElement>('colgroup > col');
    const columnsAtStart = getColumns();
    columnsAtStart.forEach((column, index) => {
      const measuredWidth = colElements?.[index]?.getBoundingClientRect().width;
      if (measuredWidth != null && measuredWidth > 0) widthsAtStart[column._key] = measuredWidth;
    });
    const minWidth = Number(col.minWidth) || 40;
    const widthAt = (clientX: number) => Math.max(minWidth, startWidth + clientX - e.clientX);
    let width = startWidth;
    let frame: number | undefined;
    const previousCursor = document.body.style.cursor;
    const previousUserSelect = document.body.style.userSelect;
    const guide = document.createElement('div');
    Object.assign(guide.style, {
      position: 'fixed',
      top: `${Math.max(0, wrapperRect.top)}px`,
      left: '0',
      width: '2px',
      height: `${Math.max(0, Math.min(window.innerHeight, wrapperRect.bottom) - Math.max(0, wrapperRect.top))}px`,
      backgroundColor: 'var(--color-primary)',
      pointerEvents: 'none',
      zIndex: '2147483647',
      transform: `translateX(${rect.right}px)`,
    });
    guide.setAttribute('aria-hidden', 'true');
    document.body.appendChild(guide);

    const onMove = (ev: MouseEvent) => {
      width = widthAt(ev.clientX);
      if (frame !== undefined) return;
      frame = requestAnimationFrame(() => {
        frame = undefined;
        guide.style.transform = `translateX(${rect.right + width - startWidth}px)`;
      });
    };
    const cleanup = () => {
      document.removeEventListener('mousemove', onMove);
      document.removeEventListener('mouseup', onUp);
      document.removeEventListener('keydown', onKeyDown);
      window.removeEventListener('blur', cleanup);
      if (frame !== undefined) cancelAnimationFrame(frame);
      guide.remove();
      document.body.style.cursor = previousCursor;
      document.body.style.userSelect = previousUserSelect;
      cancelResize = undefined;
    };
    const onUp = (ev: MouseEvent) => {
      const finalWidth = widthAt(ev.clientX);
      cleanup();
      if (finalWidth !== startWidth) {
        const nextWidths: Record<string, number> = { ...columnWidths.value, ...widthsAtStart, [col._key]: finalWidth };
        const releasedWidth = startWidth - finalWidth;
        if (releasedWidth > 0) {
          // 仅给其他可调宽的数据列分配，序号、选择、展开和操作列保持原宽。
          const receivers = columnsAtStart.filter(column => column._key !== col._key
            && !column.actions && isResizable(column) && widthsAtStart[column._key] > 0);
          const totalWidth = receivers.reduce((sum, column) => sum + widthsAtStart[column._key], 0);
          let remaining = releasedWidth;
          receivers.forEach((column, index) => {
            const added = index === receivers.length - 1
              ? remaining : releasedWidth * widthsAtStart[column._key] / totalWidth;
            nextWidths[column._key] += added;
            remaining -= added;
          });
        }
        columnWidths.value = nextWidths;
      }
    };
    const onKeyDown = (ev: KeyboardEvent) => {
      if (ev.key === 'Escape') cleanup();
    };
    cancelResize = cleanup;
    document.addEventListener('mousemove', onMove);
    document.addEventListener('mouseup', onUp);
    document.addEventListener('keydown', onKeyDown);
    window.addEventListener('blur', cleanup);
    document.body.style.cursor = 'col-resize';
    document.body.style.userSelect = 'none';
  };

  onBeforeUnmount(() => cancelResize?.());
  return { columnWidths, isResizable, onResizeStart };
}
