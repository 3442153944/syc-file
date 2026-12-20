import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import type { Ref } from 'vue';
import type { TableAction } from '../table';

/** 按真实按钮宽度折叠；观察宽度而非折叠后的高度，避免测量反复触发。 */
export function useActionOverflow(actions: Ref<TableAction[]>) {
  const container = ref<HTMLElement | null>(null);
  const measureLayer = ref<HTMLElement | null>(null);
  const fitCount = ref(Infinity);
  const forceWrap = ref(false);
  const optional = computed(() => actions.value.filter(action => !action.alwaysShow));
  const overflow = computed(() => optional.value.slice(fitCount.value));
  const showMenu = computed(() => overflow.value.length > 1);
  // alwaysShow 不参与收起，其他按钮保留原始相对顺序，不因折叠而重新排列。
  const visible = computed(() => {
    const kept = new Set(optional.value.slice(0, fitCount.value));
    if (overflow.value.length === 1) kept.add(overflow.value[0]);
    return actions.value.filter(action => action.alwaysShow || kept.has(action));
  });
  let frame = 0;
  let disposed = false;
  let resizeObserver: ResizeObserver | null = null;
  let intersectionObserver: IntersectionObserver | null = null;

  const observeButtons = () => {
    intersectionObserver?.disconnect();
    if (!container.value || typeof IntersectionObserver === 'undefined') return;
    intersectionObserver = new IntersectionObserver(entries => {
      if (disposed || !container.value || container.value.clientWidth <= 0) return;
      const truncated = entries.filter(entry => {
        if (!container.value!.contains(entry.target)) return false;
        if (entry.intersectionRatio >= 0.999) return false;
        const root = container.value!.getBoundingClientRect();
        const target = entry.boundingClientRect;
        // 只处理横向截断；虚拟滚动、页面隐藏和纵向裁剪不参与按钮折叠。
        return target.width > 0 && (target.left < root.left - 1 || target.right > root.right + 1);
      });
      if (!truncated.length) return;
      // 测量求和后仍可能受取整或外部样式影响；与 PageQuery 一样，用实际可见性逐步兜底。
      const count = Math.min(fitCount.value, optional.value.length);
      if (truncated.some(entry => (entry.target as HTMLElement).dataset.collapsible === '1') && count > 0) {
        fitCount.value = Math.max(0, count - 1);
      } else {
        forceWrap.value = true;
      }
    }, { root: container.value, threshold: [0, 0.999, 1] });
    container.value.querySelectorAll<HTMLElement>('[data-action-button]').forEach(button => intersectionObserver!.observe(button));
  };

  const measure = () => {
    const root = container.value;
    const layer = measureLayer.value;
    if (!root || !layer || root.clientWidth <= 0) return;
    const widths = Array.from(layer.querySelectorAll<HTMLElement>('[data-measure-action]'))
      .map(button => button.getBoundingClientRect().width);
    if (widths.length !== actions.value.length) return;
    const gap = Number.parseFloat(getComputedStyle(root).columnGap) || 0;
    const moreWidth = layer.querySelector<HTMLElement>('[data-measure-more]')?.getBoundingClientRect().width || 0;
    const pinned = actions.value.reduce<number[]>((result, action, index) => {
      if (action.alwaysShow) result.push(index);
      return result;
    }, []);
    const rest = actions.value.map((_, index) => index).filter(index => !actions.value[index].alwaysShow);
    const requiredWidth = (indices: number[], menu: boolean) => {
      const count = indices.length + (menu ? 1 : 0);
      return indices.reduce((sum, index) => sum + widths[index], 0)
        + (menu ? moreWidth : 0) + Math.max(0, count - 1) * gap;
    };
    forceWrap.value = false;
    // 每次宽度或按钮内容变化都重新从“全部直显”试算，容器变宽时才能自动展开回来。
    let count = rest.length;
    for (; count >= 0; count--) {
      const hidden = rest.length - count;
      const kept = [...pinned, ...rest.slice(0, count)];
      // 仅剩一个时直接显示该按钮，与 PageQuery 的处理一致。
      if (hidden === 1) kept.push(rest[count]);
      if (requiredWidth(kept, hidden > 1) <= root.clientWidth + 0.5) break;
    }
    fitCount.value = Math.max(0, count);
    // 必须直显的按钮与更多触发器也放不下时，不再继续折叠，允许换行保留操作入口。
    if (count < 0) forceWrap.value = true;
    void nextTick(observeButtons);
  };
  const scheduleMeasure = () => {
    if (disposed || frame) return;
    frame = requestAnimationFrame(() => { frame = 0; if (!disposed) measure(); });
  };
  watch(actions, () => { void nextTick(scheduleMeasure); }, { deep: true });
  watch([visible, showMenu], () => { void nextTick(observeButtons); });
  onMounted(() => {
    let previousWidth = -1;
    let previousMeasureWidth = -1;
    if (typeof ResizeObserver !== 'undefined' && container.value) {
      resizeObserver = new ResizeObserver(() => {
        const width = container.value?.getBoundingClientRect().width || 0;
        const measureWidth = measureLayer.value?.getBoundingClientRect().width || 0;
        // 只响应容器宽度或完整测量层宽度变化；折叠导致行高变化不能反过来触发新一轮测量。
        if (Math.abs(width - previousWidth) < 0.5 && Math.abs(measureWidth - previousMeasureWidth) < 0.5) return;
        previousWidth = width;
        previousMeasureWidth = measureWidth;
        scheduleMeasure();
      });
      resizeObserver.observe(container.value);
      if (measureLayer.value) resizeObserver.observe(measureLayer.value);
    }
    window.addEventListener('resize', scheduleMeasure);
    scheduleMeasure();
  });
  onBeforeUnmount(() => {
    // 虚拟滚动会频繁卸载操作单元格，必须释放帧任务、观察器与窗口监听。
    disposed = true;
    if (frame) cancelAnimationFrame(frame);
    resizeObserver?.disconnect();
    intersectionObserver?.disconnect();
    window.removeEventListener('resize', scheduleMeasure);
  });
  return { container, measureLayer, visible, overflow, showMenu, forceWrap };
}
