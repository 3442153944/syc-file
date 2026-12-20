import { ref, computed, onMounted, onUpdated, onBeforeUnmount, type Ref } from 'vue';

/** 保留原生滚动容器，使用覆盖在表格上方的滚动条，不占用列宽或行高。 */
export function useOverlayScrollbars(wrapper: Ref<HTMLElement | null>, inner: Ref<HTMLElement | null>) {
  const metrics = ref({ width: 0, height: 0, scrollWidth: 0, scrollHeight: 0 });
  const horizontalThumb = ref<HTMLElement | null>(null);
  const verticalThumb = ref<HTMLElement | null>(null);
  let layoutDirty = true;
  const dragging = ref(false);
  const layerStyle = ref<Record<string, string>>({});
  let frame = 0;
  let observer: ResizeObserver | undefined;
  let stopDrag: (() => void) | undefined;
  const refresh = () => {
    if (frame) return;
    frame = requestAnimationFrame(() => {
      frame = 0;
      const el = wrapper.value;
      if (!el) return;
      const next = {
        width: el.clientWidth, height: el.clientHeight,
        scrollWidth: el.scrollWidth, scrollHeight: el.scrollHeight,
      };
      if (Object.keys(next).some(key => next[key as keyof typeof next] !== metrics.value[key as keyof typeof next])) {
        metrics.value = next;
      }
      // 位移只更新滑块 DOM，避免每滚一个像素都触发表格 render/diff。
      if (horizontalThumb.value) horizontalThumb.value.style.transform = `translateX(${geometry('x').offset}px)`;
      if (verticalThumb.value) verticalThumb.value.style.transform = `translateY(${geometry('y').offset}px)`;
      if (!layoutDirty) return;
      layoutDirty = false;
      const bounds = el.getBoundingClientRect();
      const parent = el.closest('.yl-table-content')?.getBoundingClientRect();
      if (parent) {
        const style = {
          left: `${bounds.left - parent.left + el.clientLeft}px`,
          top: `${bounds.top - parent.top + el.clientTop}px`,
          width: `${el.clientWidth}px`, height: `${el.clientHeight}px`,
        };
        if (Object.keys(style).some(key => style[key as keyof typeof style] !== layerStyle.value[key])) layerStyle.value = style;
      }
    });
  };
  const horizontal = computed(() => metrics.value.scrollWidth > metrics.value.width + 1);
  const vertical = computed(() => metrics.value.scrollHeight > metrics.value.height + 1);
  const geometry = (axis: 'x' | 'y') => {
    const m = metrics.value;
    const viewport = axis === 'x' ? m.width : m.height;
    const total = axis === 'x' ? m.scrollWidth : m.scrollHeight;
    const position = (axis === 'x' ? wrapper.value?.scrollLeft : wrapper.value?.scrollTop) || 0;
    const otherVisible = axis === 'x' ? vertical.value : horizontal.value;
    const track = Math.max(0, viewport - 4 - (otherVisible ? 10 : 0));
    const thumb = Math.min(track, Math.max(24, total ? track * viewport / total : track));
    const travel = track - thumb;
    const range = Math.max(0, total - viewport);
    return { track, thumb, travel, range, offset: range ? position / range * travel : 0 };
  };
  const horizontalStyle = computed(() => {
    const g = geometry('x');
    return { width: `${g.thumb}px` };
  });
  const verticalStyle = computed(() => {
    const g = geometry('y');
    return { height: `${g.thumb}px` };
  });
  const setPosition = (axis: 'x' | 'y', value: number) => {
    const el = wrapper.value;
    if (!el) return;
    if (axis === 'x') el.scrollLeft = value;
    else el.scrollTop = value;
    refresh();
  };
  const startDrag = (event: PointerEvent, axis: 'x' | 'y') => {
    if (event.button !== 0) return;
    event.preventDefault();
    stopDrag?.();
    const el = wrapper.value;
    if (!el) return;
    const g = geometry(axis);
    const start = axis === 'x' ? event.clientX : event.clientY;
    const position = axis === 'x' ? el.scrollLeft : el.scrollTop;
    const move = (e: PointerEvent) => {
      const delta = (axis === 'x' ? e.clientX : e.clientY) - start;
      setPosition(axis, position + (g.travel ? delta / g.travel * g.range : 0));
    };
    const previousUserSelect = document.body.style.userSelect;
    document.body.style.userSelect = 'none';
    dragging.value = true;
    const stop = () => {
      document.removeEventListener('pointermove', move);
      document.removeEventListener('pointerup', stop);
      document.removeEventListener('pointercancel', stop);
      window.removeEventListener('blur', stop);
      document.body.style.userSelect = previousUserSelect;
      dragging.value = false;
      stopDrag = undefined;
    };
    stopDrag = stop;
    document.addEventListener('pointermove', move);
    document.addEventListener('pointerup', stop);
    document.addEventListener('pointercancel', stop);
    window.addEventListener('blur', stop);
  };
  const seek = (event: PointerEvent, axis: 'x' | 'y') => {
    if (event.button !== 0 || event.target !== event.currentTarget) return;
    event.preventDefault();
    const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
    const g = geometry(axis);
    const point = axis === 'x' ? event.clientX - rect.left : event.clientY - rect.top;
    setPosition(axis, g.travel ? (point - g.thumb / 2) / g.travel * g.range : 0);
  };
  onMounted(() => {
    wrapper.value?.addEventListener('scroll', refresh, { passive: true });
    if (typeof ResizeObserver !== 'undefined') {
      observer = new ResizeObserver(() => { layoutDirty = true; refresh(); });
      if (wrapper.value) observer.observe(wrapper.value);
      if (inner.value) observer.observe(inner.value);
    }
    refresh();
  });
  onUpdated(() => { layoutDirty = true; refresh(); });
  onBeforeUnmount(() => {
    wrapper.value?.removeEventListener('scroll', refresh);
    observer?.disconnect();
    if (frame) cancelAnimationFrame(frame);
    stopDrag?.();
  });
  return { horizontal, vertical, horizontalStyle, verticalStyle, layerStyle, horizontalThumb, verticalThumb, dragging, startDrag, seek };
}
