import { nextTick, onBeforeUnmount, onDeactivated, ref, watch, type Ref } from 'vue';

// 所有主表、子表及表头共用一个悬停所有者，不为每个单元格注册全局监听。
let activeClose: (() => void) | null = null;

export function useTextTooltip(enabled: Ref<boolean>) {
  const cellRef = ref<HTMLElement | null>(null);
  const tipRef = ref<any>(null);
  const tipMounted = ref(false);
  let generation = 0;

  const closeOutside = (event: MouseEvent) => {
    if (!cellRef.value?.contains(event.target as Node)) unmountTip();
  };
  const closeOnKey = (event: KeyboardEvent) => {
    if (event.key === 'Escape') unmountTip();
  };
  const listen = (add: boolean) => {
    const method = add ? 'addEventListener' : 'removeEventListener';
    (document as any)[method]('mousemove', closeOutside, true);
    (document as any)[method]('scroll', unmountTip, true);
    (document as any)[method]('mousedown', unmountTip, true);
    (document as any)[method]('visibilitychange', unmountTip);
    (document as any)[method]('keydown', closeOnKey);
    (window as any)[method]('blur', unmountTip);
    (window as any)[method]('resize', unmountTip);
  };
  const unmountTip = () => {
    generation++;
    if (activeClose === unmountTip) { activeClose = null; listen(false); }
    const tip = tipRef.value;
    // iView 的关闭方法仍延迟100ms，且浮层 mouseenter 会重新打开，必须同步取消。
    if (tip) { clearTimeout(tip.timeout); tip.timeout = null; tip.visible = false; }
    tipMounted.value = false;
  };
  const mountTip = () => {
    activeClose?.();
    if (!enabled.value) return;
    const text = cellRef.value?.querySelector<HTMLElement>('.yl-table-cell-nowrap');
    if (!text || text.scrollWidth <= text.clientWidth + 1) return;
    activeClose = unmountTip;
    listen(true);
    const current = ++generation;
    tipMounted.value = true;
    nextTick(() => {
      if (current !== generation) return;
      if (!cellRef.value?.matches(':hover')) { unmountTip(); return; }
      const tip = tipRef.value;
      if (!tip) { unmountTip(); return; }
      // transfer到body的文本提示不接受鼠标，避免遮挡单元格或靠自身hover续命。
      if (tip.$refs?.popper) tip.$refs.popper.style.pointerEvents = 'none';
      tip.handleShowPopper?.();
    });
  };
  watch(enabled, unmountTip);
  onDeactivated(unmountTip);
  onBeforeUnmount(unmountTip);
  return { cellRef, tipRef, tipMounted, mountTip, unmountTip };
}
