import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch, type ComputedRef, type Ref } from 'vue';

/** 真正产生滚动的那个容器：元素、取元素的函数、或 ref 都行 */
export type ScrollContainerSource =
  | HTMLElement
  | null
  | (() => HTMLElement | null)
  | Ref<HTMLElement | null>;

export interface VirtualOptions {
  /** 可视区上下各预加载的行数，默认 12；附近旧行滚动停止后回收。 */
  bufferRows?: number;
  /** 没测量过的行按多高预估。是个常量，不会被动态改写，行被渲染到时换成它自己的实测值。默认 40 */
  estimatedRowHeight?: number;
  /** 是否同时做横向卸载：出了左右边界的列只留空 td、不渲染单元格内容。默认 true */
  columns?: boolean;
  /**
   * 真正产生滚动的容器元素。不传就用 YlTable 自己的滚动区(那需要给表格设 height)。
   * 表格被塞在 Modal/Drawer 里、由外层容器滚动时，把那个元素传进来。
   */
  container?: ScrollContainerSource;
  /** @deprecated 已取消逐行揭示动画，此参数不再生效。 */
  revealDuration?: number;
}

interface DisplayRow {
  row: any;
  index: number;
}

export interface VisibleRow extends DisplayRow {
  /** 在 displayRows 里的下标(斑马纹/合并单元格要用真实显示序，不能用切片后的序号) */
  viewIndex: number;
}

/** 实测高度和已记录值差多少才算"真的变了"，低于这个值静默通过 */
const SIZE_EPSILON = 0.01;

/**
 * 一次最多渲染多少行。纯属兜底：外层容器还没拿到确定高度的那一两帧里，
 * clientHeight 会等于整表内容高度，照它算出来的窗口就是"全部行"，
 * 500 行一次性挂出来就是一次几秒的卡死。真实视口再高也放不下 200 行(那得一万像素)，
 * 所以封在这里不会误伤正常场景，容器尺寸就位后下一帧自然收敛到十几行。
 */
const MAX_WINDOW_ROWS = 200;

/**
 * 行尺寸元数据缓存，抄的是 react-window / element-plus dynamic-size-list 那套：
 * `sizes` 存每行高度(没测过的填预估值)，`offsets` 是惰性推进的前缀和，
 * `lastValid` 记录前缀和算到哪了。改某行高度时只把 `lastValid` 回退到那一行(局部失效)，
 * 后面的偏移下次用到再补，不做全量重算。
 *
 * 没用树状数组：offsets 是顺序推进的连续内存，缓存局部性比树好，
 * 而且滚动是单调的，`lastValid` 基本只涨不退，摊还下来每帧就是几次加法。
 */
class RowMetrics {
  private sizes = new Float64Array(0);
  private offsets = new Float64Array(1);
  private n = 0;
  /** offsets[0..lastValid] 有效 */
  private lastValid = 0;
  /** 所有行高之和，O(1) 拿总高用 */
  private sumAll = 0;

  reset(n: number, estimated: number, sizeOf: (i: number) => number | undefined) {
    this.n = n;
    this.sizes = new Float64Array(n);
    this.offsets = new Float64Array(n + 1);
    this.lastValid = 0;
    this.sumAll = 0;
    for (let i = 0; i < n; i++) {
      const h = sizeOf(i) ?? estimated;
      this.sizes[i] = h;
      this.sumAll += h;
    }
  }

  get size(): number {
    return this.n;
  }

  /** 改一行高度；返回相对原值的差值(0 表示没变、什么都没做) */
  setSize(i: number, h: number): number {
    if (i < 0 || i >= this.n) return 0;
    const delta = h - this.sizes[i];
    if (Math.abs(delta) < SIZE_EPSILON) return 0;
    this.sizes[i] = h;
    this.sumAll += delta;
    // 局部失效：这一行之后的偏移全部作废，下次用到再往后补
    if (this.lastValid > i) this.lastValid = i;
    return delta;
  }

  /** 第 i 行顶部的偏移(i 可以取 n，表示整表底部)。惰性补前缀和 */
  offsetOf(i: number): number {
    const target = Math.max(0, Math.min(i, this.n));
    if (target <= this.lastValid) return this.offsets[target];
    let o = this.offsets[this.lastValid];
    for (let k = this.lastValid; k < target; k++) {
      o += this.sizes[k];
      this.offsets[k + 1] = o;
    }
    this.lastValid = target;
    return o;
  }

  totalSize(): number {
    return this.sumAll;
  }

  /** y 落在第几行：先指数补齐前缀和，再在已算好的区间里二分 */
  findStart(y: number): number {
    if (this.n === 0 || y <= 0) return 0;
    // 指数增长地往后补，避免为了找一个位置把整表前缀和都算出来
    let bound = Math.max(1, this.lastValid);
    while (bound < this.n && this.offsetOf(bound) <= y) bound = Math.min(this.n, bound * 2);
    // bound到达n时while会短路，必须补齐偏移后才能二分，避免读取默认的0。
    this.offsetOf(bound);
    let lo = 0;
    let hi = bound;
    while (lo < hi) {
      const mid = (lo + hi + 1) >> 1;
      if (this.offsets[mid] <= y) lo = mid;
      else hi = mid - 1;
    }
    return Math.min(lo, this.n - 1);
  }

  /** 从 start 往下累加，直到越过 bottom，返回最后一个还露头的行 */
  findStop(start: number, bottom: number): number {
    if (this.n === 0) return 0;
    let i = Math.max(0, Math.min(start, this.n - 1));
    let o = this.offsetOf(i);
    while (i < this.n - 1 && o + this.sizes[i] < bottom) {
      o += this.sizes[i];
      i++;
    }
    return i;
  }
}

/**
 * 表格虚拟滚动：预测为主、测量为辅。
 *
 * 参考 TanStack Virtual 和 element-plus 的 dynamic-size-list，两家的共同点是
 * **不用相交观察去盯视口**，而是纯数学预测：
 *
 * **预测（每一帧）**——只读滚动容器的 `scrollTop` / `clientHeight` 两个属性，
 * 配合行尺寸前缀和二分出可见区间，上下再各留 bufferRows 行缓冲(overscan)。
 * 不做任何 getBoundingClientRect、不遍历祖先、不算多级裁剪区，
 * 所以滚动帧里不存在强制同步布局(Layout Thrashing)。
 * 滚动容器由调用方指定(virtual.container)，套了几层 Modal/Drawer 都无所谓——
 * 谁滚就把谁传进来，比程序去猜可靠得多也便宜得多。
 *
 * **测量（只测看得见的）**——当前挂载的这十几行 <tr> 注册进同一个 ResizeObserver。
 * 尺寸真的变了才写回 sizes 并做局部失效，保留亚像素精度，没变就静默通过，
 * 不重算也不重渲染，从根上掐掉"渲染 → 测量 → 再渲染"的自激循环。
 * 窗口外的行**根本不测量**，一律按预估值静默通过，滚到了自然会被测到。
 * ResizeObserver 回调在浏览器完成布局之后触发，读 borderBoxSize 不额外引发重排。
 *
 * **滚动补偿**——某行实测值和预估值有差，且这行整个在当前滚动位置之上时，
 * 把差值补进 scrollTop（TanStack 的 scrollAdjustments）。不补的话，
 * 上方内容一被测量、总高一变，用户眼前的内容就会跳。
 *
 * **双 spacer**——<tbody> 首尾各放一个空 <tr> 撑住窗口外那些行占的高度。
 * 原生 <table> 不需要改成 position:absolute，列宽对齐、固定列 sticky、
 * 吸顶表头全部原样可用，同时 DOM 行数死死压在十几行。
 *
 * 窗口内的行一次完成挂载，不插入空壳或淡入动画，避免滚动时重复揭示导致闪烁。
 *
 * 已知不适用场景（调用方自己避开）：
 * - spanMethod 跨行合并：跨行的两端可能一个在窗口内一个已卸载，rowspan 会错位。
 * - 展开行(expandRender/expandConfig)：展开内容高度不归本机制管。
 * - 整表校验不能走 iView 的 Form.validate()：窗口外的行没有 FormItem，会被静默放行。
 *   YlTable 已在 virtual 打开时自动改走数据侧校验，见 useTableValidate.ts。
 */
export function useVirtualRows(
  props: any,
  displayRows: ComputedRef<DisplayRow[]>,
  renderColumns: ComputedRef<any[]>,
  refs: {
    tbodyEl: Ref<HTMLElement | null>;
    /** YlTable 自己的滚动区，调用方没指定容器时用它 */
    wrapperEl: Ref<HTMLElement | null>;
    /** 上下两个占位 td。高度是命令式直接写的，不走响应式，见 writeSpacers */
    topSpacerTdEl: Ref<HTMLElement | null>;
    bottomSpacerTdEl: Ref<HTMLElement | null>;
  },
) {
  const options = computed(() => {
    const raw: VirtualOptions =
      props.virtual && typeof props.virtual === 'object' ? props.virtual : {};
    return {
      bufferRows: Math.max(0, Math.floor(raw.bufferRows ?? 12)),
      estimatedRowHeight: raw.estimatedRowHeight ?? 40,
      columns: raw.columns ?? true,
      container: raw.container,
    };
  });

  const supported = typeof window !== 'undefined' && typeof ResizeObserver !== 'undefined';
  const enabled = computed(() => !!props.virtual && supported);

  // ================= 滚动容器 =================

  let scroller: HTMLElement | null = null;

  /**
   * 解析调用方给的容器；没给就用表格自己的滚动区。
   *
   * 兜底：表格自己的滚动区靠 height:100% 继承链才会生效，外层没给确定高度时它不滚、
   * 真正在滚的是外面某一层(比如没用 MtModal 的弹框里那个 .ivu-modal-body)。
   * 这时候往上找一次真正在滚的祖先，免得虚拟滚动因为读到的 scrollTop 恒为 0 而整个失灵。
   * 只在挂载/换数据时走一次，不是每帧——每帧遍历祖先正是要避免的事；
   * 拿不准的场景请直接用 virtual.container 显式指定，不要指望这条兜底。
   */
  const resolveContainer = (): HTMLElement | null => {
    const src = options.value.container;
    if (typeof src === 'function') return src();
    if (src && typeof src === 'object' && 'value' in (src as any)) {
      return (src as Ref<HTMLElement | null>).value;
    }
    if (src) return src as HTMLElement;

    const wrapper = refs.wrapperEl.value;
    if (!wrapper) return null;
    if (wrapper.scrollHeight > wrapper.clientHeight) return wrapper;
    let node = wrapper.parentElement;
    while (node && node !== document.body) {
      if (node.scrollHeight > node.clientHeight) {
        const overflow = window.getComputedStyle(node).overflowY;
        if (/(auto|scroll|overlay)/.test(overflow)) return node;
      }
      node = node.parentElement;
    }
    return wrapper;
  };

  /**
   * 表格内容顶部相对滚动容器内容顶部的距离。
   * 表格上方还有别的东西时(比如外层容器里的表单)必须减掉它，否则行偏移和滚动量对不上。
   * 只在挂载/换数据/容器尺寸变化时量一次，绝不进滚动帧。
   */
  let originTop = 0;
  const measureOrigin = () => {
    const el = scroller;
    const tbody = refs.tbodyEl.value;
    if (!el || !tbody) return;
    originTop = el.scrollTop + (tbody.getBoundingClientRect().top - el.getBoundingClientRect().top);
  };

  // ================= 尺寸缓存 =================

  /** 实测过的行高，按数据下标存(排序会让显示序变，行身份不变) */
  const measured = new Map<number, number>();
  /** 数据下标 → 显示序下标。RO 回调里要按数据下标回写行高，不能每次 findIndex 扫一遍 */
  const posOfData = new Map<number, number>();
  const metrics = new RowMetrics();

  const rebuildCaches = () => {
    forceWindow = true; // 行集合变了，之前那个窗口的上下界没有参考意义了
    const rows = displayRows.value;
    posOfData.clear();
    for (let i = 0; i < rows.length; i++) posOfData.set(rows[i].index, i);
    metrics.reset(rows.length, options.value.estimatedRowHeight, (i) => measured.get(rows[i].index));
  };

  // ================= 窗口 =================

  const start = ref(0);
  const end = ref(-1);

  /**
   * spacer 高度改成命令式直接写 style，不走响应式。
   *
   * 它俩本来是两个 ref，一变就要走 Vue 的 patch：整棵表重新 render、diff、更新属性，
   * 而实际结果只是两个 td 的 height 变了几十像素。滚动时这是每次窗口变化都要付的固定开销。
   * 直接写 DOM 之后，窗口没变但行高被重新测量时也能单独把 spacer 对齐，不用惊动渲染。
   * 用 last* 记住上次写的值，值没变就不写——写 style 本身也会让浏览器排一次重排。
   */
  let lastTopSpacer = -1;
  let lastBottomSpacer = -1;
  const writeSpacers = (above: number, below: number) => {
    const topEl = refs.topSpacerTdEl.value;
    const bottomEl = refs.bottomSpacerTdEl.value;
    if (topEl && above !== lastTopSpacer) {
      topEl.style.height = `${above}px`;
      lastTopSpacer = above;
    }
    if (bottomEl && below !== lastBottomSpacer) {
      bottomEl.style.height = `${below}px`;
      lastBottomSpacer = below;
    }
  };

  /** 按当前窗口和当前行高把 spacer 高度对齐一次 */
  const refreshSpacers = () => {
    if (!enabled.value || end.value < start.value) {
      writeSpacers(0, 0);
      return;
    }
    writeSpacers(
      metrics.offsetOf(start.value),
      metrics.totalSize() - metrics.offsetOf(end.value + 1),
    );
  };

  /**
   * 强制重算标志：正常滚动保留附近已挂载的行，数据或容器变化时必须重新定位，
   * 否则会一直用着过期的窗口。置位后由下一次 measureRange 消费掉。
   */
  let forceWindow = true;

  const applyWindow = (s: number, e: number, above: number, below: number) => {
    const changed = s !== start.value || e !== end.value;
    start.value = s;
    end.value = e;
    writeSpacers(above, below);
    if (changed) {
      nextTick(syncObserved);
    }
  };

  // 可见区同步补齐；屏外缓冲在浏览器空闲时小批补齐，滚动期间只扩展附近窗口。
  let targetStart = 0;
  let targetEnd = -1;
  let direction = 1;
  let lastMeasuredTop = 0;
  let trimWindow = false;
  let bufferTask: number | undefined;
  let bufferTimer: ReturnType<typeof setTimeout> | undefined;
  const idleHost = window as typeof window & {
    requestIdleCallback?: (callback: (deadline: { timeRemaining(): number; didTimeout: boolean }) => void, options?: { timeout: number }) => number;
    cancelIdleCallback?: (id: number) => void;
  };
  const cancelBuffer = () => {
    if (bufferTask !== undefined) idleHost.cancelIdleCallback?.(bufferTask);
    if (bufferTimer !== undefined) clearTimeout(bufferTimer);
    bufferTask = undefined;
    bufferTimer = undefined;
  };
  const commitRange = (s: number, e: number) => {
    applyWindow(s, e, metrics.offsetOf(s), metrics.totalSize() - metrics.offsetOf(e + 1));
  };
  const fillBuffer = () => {
    bufferTask = undefined;
    bufferTimer = undefined;
    if (!enabled.value || !scroller || metrics.size === 0) return;
    // 用户已经滚到别处时，旧游标的缓冲任务不再创建无用组件。
    if (frame || scroller.scrollTop !== lastMeasuredTop) {
      scheduleMeasure();
      return;
    }
    let s = start.value;
    let e = end.value;
    let budget = Math.min(4, Math.max(0, MAX_WINDOW_ROWS - (e - s + 1)));
    const before = () => {
      const count = Math.min(budget, Math.max(0, s - targetStart));
      s -= count;
      budget -= count;
    };
    const after = () => {
      const count = Math.min(budget, Math.max(0, targetEnd - e));
      e += count;
      budget -= count;
    };
    if (direction >= 0) { after(); before(); }
    else { before(); after(); }
    if (s !== start.value || e !== end.value) {
      commitRange(s, e);
      // 等本批 DOM 完成后才预约下一批，避免把多批工作合并进同一轮 patch。
      nextTick(queueBuffer);
    }
  };
  const queueBuffer = () => {
    if (!enabled.value || bufferTask !== undefined || bufferTimer !== undefined) return;
    if (start.value <= targetStart && end.value >= targetEnd) return;
    if (end.value - start.value + 1 >= MAX_WINDOW_ROWS) return;
    if (idleHost.requestIdleCallback) {
      bufferTask = idleHost.requestIdleCallback(deadline => {
        bufferTask = undefined;
        if (!deadline.didTimeout && deadline.timeRemaining() < 4) { queueBuffer(); return; }
        fillBuffer();
      }, { timeout: 80 });
    } else {
      bufferTimer = setTimeout(fillBuffer, 32);
    }
  };

  const measureRange = () => {
    if (!enabled.value) return;
    const total = metrics.size;
    if (total === 0) {
      cancelBuffer();
      targetStart = 0;
      targetEnd = -1;
      applyWindow(0, -1, 0, 0);
      return;
    }
    const el = scroller;
    if (!el || el.clientHeight <= 0) return;
    const delta = el.scrollTop - lastMeasuredTop;
    if (delta) direction = Math.sign(delta);
    lastMeasuredTop = el.scrollTop;
    const scrollTop = Math.max(0, el.scrollTop - originTop);
    const first = metrics.findStart(scrollTop);
    const last = Math.min(metrics.findStop(first, scrollTop + el.clientHeight), first + MAX_WINDOW_ROWS - 1);
    const buffer = Math.min(options.value.bufferRows, Math.floor((MAX_WINDOW_ROWS - (last - first + 1)) / 2));
    targetStart = Math.max(0, first - buffer);
    targetEnd = Math.min(total - 1, last + buffer);

    let s = start.value;
    let e = end.value;
    // 保留邻近旧行以支持快速往返；远距离跳转直接定位目标，绝不挂载中间经过的行。
    const retainedStart = Math.min(s, first);
    const retainedEnd = Math.max(e, last);
    const retentionLimit = Math.min(MAX_WINDOW_ROWS, Math.max(80, (last - first + 1) * 4 + buffer * 2));
    if (forceWindow || e < s || retainedEnd - retainedStart + 1 > retentionLimit) {
      s = first;
      e = last;
    } else {
      s = retainedStart;
      e = retainedEnd;
    }
    if (trimWindow) {
      s = Math.max(s, targetStart);
      e = Math.min(e, targetEnd);
      trimWindow = false;
    }
    forceWindow = false;
    commitRange(s, e);
    queueBuffer();
  };

  let frame = 0;
  /** 输入和尺寸变化合并到下一帧，可见内容优先于后台缓冲。 */
  const scheduleMeasure = () => {
    if (frame || !enabled.value) return;
    frame = requestAnimationFrame(() => {
      frame = 0;
      if (scrollInputPending) {
        scrollInputPending = false;
        markScrolling();
      }
      flushScrollAdjustment();
      measureRange();
      // 不管窗口有没有变，都把 spacer 对齐一次：行高被重新测量时窗口可能是冻结的，
      // 但偏移已经变了，spacer 不跟上滚动条长度就会飘。命令式写 DOM，值没变不写
      refreshSpacers();
      measureColumnRange();
    });
  };

  /**
   * 种子窗口：measureRange 要等容器就位才跑得了，中间那一帧不能是空表。
   * 按预估行高先点亮一批，spacer 也按预估值撑上
   */
  const seedWindow = () => {
    const total = metrics.size;
    if (total === 0) {
      start.value = 0;
      end.value = -1;
      writeSpacers(0, 0);
      return;
    }
    const count = Math.min(total, 20);
    start.value = 0;
    end.value = count - 1;
    writeSpacers(0, metrics.totalSize() - metrics.offsetOf(count));
  };

  /**
   * 交给模板渲染的行。
   * 包装对象走对象池复用：每次窗口变化都 `{...row}` 展开一批新对象的话，
   * 快速滚动时每秒产生几千个临时小对象，把 V8 新生代 GC 频繁踢起来，表现就是掉帧。
   * pool 只增不减，out 只改长度，稳态下这里零分配。
   */
  const pool: VisibleRow[] = [];
  const out: VisibleRow[] = [];
  const visibleRows = computed<VisibleRow[]>(() => {
    const rows = displayRows.value;
    let s = 0;
    let e = rows.length - 1;
    if (enabled.value) {
      s = Math.max(0, start.value);
      e = Math.min(rows.length - 1, end.value);
    }
    const count = Math.max(0, e - s + 1);
    for (let k = 0; k < count; k++) {
      const src = rows[s + k];
      let item = pool[k];
      if (!item) {
        item = { row: null, index: -1, viewIndex: -1 };
        pool[k] = item;
      }
      item.row = src.row;
      item.index = src.index;
      item.viewIndex = s + k;
      out[k] = item;
    }
    out.length = count;
    return out;
  });

  // ================= 测量：单个 ResizeObserver =================

  let observer: ResizeObserver | null = null;
  /** 当前已登记的元素，用来做增量 diff，不做整体推倒重建 */
  const observed = new Set<Element>();
  const nextTargets = new Set<Element>();
  /** 待补偿的滚动量。攒到下一帧一次性写，不在 RO 回调里直接改 scrollTop，
   *  免得触发浏览器的 "ResizeObserver loop" 告警 */
  let pendingScrollAdjust = 0;

  const readHeight = (entry: ResizeObserverEntry): number => {
    // contentRect 不含 border/padding，行高要的是 border-box
    const box = (entry as any).borderBoxSize;
    if (box && box.length) return box[0].blockSize;
    return (entry.target as HTMLElement).offsetHeight;
  };

  const onResize: ResizeObserverCallback = (entries) => {
    let dirty = false;
    for (let i = 0; i < entries.length; i++) {
      const entry = entries[i];
      const el = entry.target as HTMLElement;

      // 容器自己尺寸变了：可视高度变了，窗口要重算
      if (el === scroller) {
        // 外层(比如 MtModal)晚一步才把弹框内容封顶成确定高度，表格自己的滚动区是那之后
        // 才开始滚的。这时候当初兜底选中的祖先已经不是真正的滚动容器了，要换回来
        const wrapper = refs.wrapperEl.value;
        if (wrapper && scroller !== wrapper && wrapper.scrollHeight > wrapper.clientHeight) {
          nextTick(settle);
          return;
        }
        measureOrigin();
        dirty = true;
        forceWindow = true; // 可视高度变了，窗口大小本身要跟着变
        continue;
      }

      const raw = el.dataset.vrow;
      if (raw === undefined) continue;
      const dataIndex = Number(raw);
      if (Number.isNaN(dataIndex)) continue;
      const pos = posOfData.get(dataIndex);
      if (pos === undefined) continue;

      const h = readHeight(entry);
      if (h <= 0) continue;
      const delta = metrics.setSize(pos, h);
      // 尺寸没变(或变化小于精度阈值)：静默通过，不重算也不重渲染
      if (delta === 0) continue;
      measured.set(dataIndex, h);
      dirty = true;
      // 行高变了只需要把 spacer 高度对齐(命令式写 DOM，不惊动渲染)，
      // 行高测量不强制丢弃已有窗口，避免新行测量又触发旧行卸载。

      // 这行整个在当前滚动位置之上：它变高变矮会把下方内容顶走，
      // 把差值补进 scrollTop，用户眼前的内容才不会跳(TanStack 的 scrollAdjustments)
      if (scroller && metrics.offsetOf(pos) + h <= scroller.scrollTop - originTop) {
        pendingScrollAdjust += delta;
      }
    }
    if (dirty) scheduleMeasure();
  };

  const flushScrollAdjustment = () => {
    if (!pendingScrollAdjust || !scroller) return;
    scroller.scrollTop += pendingScrollAdjust;
    pendingScrollAdjust = 0;
  };

  /**
   * 登记测量目标：只登记当前挂载的这十几行，增量 diff。
   * 窗口挪一行就把十几个目标全部 unobserve 再 observe，等于在 C++ 层反复创建销毁，
   * 还会灌一堆无效回调；这里只处理真正进出窗口的那一两个。
   */
  const syncObserved = () => {
    if (!enabled.value || !observer) return;
    nextTargets.clear();
    if (scroller) nextTargets.add(scroller);
    const tbody = refs.tbodyEl.value;
    if (tbody) {
      // 直接遍历子节点，不走选择器引擎
      const children = tbody.children;
      for (let i = 0; i < children.length; i++) {
        const el = children[i] as HTMLElement;
        if (el.dataset && el.dataset.vrow !== undefined) nextTargets.add(el);
      }
    }
    observed.forEach((el) => {
      if (!nextTargets.has(el)) {
        observer!.unobserve(el);
        observed.delete(el);
      }
    });
    nextTargets.forEach((el) => {
      if (!observed.has(el)) {
        observer!.observe(el);
        observed.add(el);
      }
    });
  };

  // ================= 横向 =================

  const colWidth = (col: any): number => Number(col._dynWidth) || Number(col._flexWidth) || Number(col.width) || Number(col.minWidth) || 0;

  /**
   * 列宽在列配置里是确定值，横向计算是精确的，累积宽度算一次就够。
   * 有列没给宽度(靠内容自适应)时算不出来，横向直接放弃、全列渲染——
   * 列数一般就十几个，比算错列宽导致错位划算。
   */
  const colVirtualUsable = computed(() => {
    if (!enabled.value || !options.value.columns || props.hideHeader) return false;
    return renderColumns.value.every((c: any) => colWidth(c) > 0);
  });

  /** 每列左边界的累积宽度，长度 = 列数 + 1 */
  let colOffsets: number[] = [];
  /** 上次算横向窗口时的 scrollLeft，纯上下滚动时横向根本没变，measureColumnRange 里靠它
   *  跳过重复的二分查找。列宽变了(rebuildColOffsets 被调)必须失效，否则同一个 scrollLeft
   *  像素值在新列宽下对应的列范围可能完全不同，还照旧短路就会拿着过期的 colStart/colEnd */
  let lastColScrollLeft = -1;
  let lastColViewport = -1;
  const rebuildColOffsets = () => {
    const cols = renderColumns.value;
    colOffsets = new Array(cols.length + 1);
    colOffsets[0] = 0;
    for (let i = 0; i < cols.length; i++) colOffsets[i + 1] = colOffsets[i] + colWidth(cols[i]);
    lastColScrollLeft = -1;
  };

  const findCol = (x: number): number => {
    let lo = 0;
    let hi = colOffsets.length - 2;
    if (hi < 0) return 0;
    while (lo < hi) {
      const mid = (lo + hi + 1) >> 1;
      if (colOffsets[mid] <= x) lo = mid;
      else hi = mid - 1;
    }
    return lo;
  };

  const colStart = ref(0);
  const colEnd = ref(0);
  // 第一次横向计算跑完之前先全列渲染：此时 colStart/colEnd 还是 0，直接拿去判断会只剩第一列
  const colsReady = ref(false);

  const measureColumnRange = () => {
    if (!colVirtualUsable.value) return;
    const el = scroller;
    if (!el) return;
    const colOffsetsStale = colOffsets.length !== renderColumns.value.length + 1;
    if (!colOffsetsStale && colsReady.value && el.scrollLeft === lastColScrollLeft && el.clientWidth === lastColViewport) return;
    if (colOffsetsStale) rebuildColOffsets();
    lastColScrollLeft = el.scrollLeft;
    lastColViewport = el.clientWidth;

    // 左右各留一列左右的余量，避免横向微调就抖动重渲染
    const buffer = 120;
    const fromX = el.scrollLeft - buffer;
    const toX = el.scrollLeft + el.clientWidth + buffer;
    const last = renderColumns.value.length - 1;
    const s = Math.min(last, findCol(Math.max(0, fromX)));
    const e = Math.min(last, findCol(Math.max(0, toX)));
    if (s === colStart.value && e === colEnd.value && colsReady.value) return;
    colStart.value = s;
    colEnd.value = e;
    colsReady.value = true;
  };

  /** 固定列一直贴在可视区边上，永远算在可见范围内 */
  const isFixedCol = (col: any) =>
    col?.fixed === 'left' || col?.fixed === 'right' || col?.fixed === true;

  const isColLoaded = (i: number): boolean => {
    if (!colVirtualUsable.value || !colsReady.value) return true;
    if (isFixedCol(renderColumns.value[i])) return true;
    return i >= colStart.value && i <= colEnd.value;
  };

  // ================= 挂载 / 卸载 =================

  /**
   * 滚动期间给滚动区挂个类名，CSS 里把过渡动画整个关掉。
   * 表格的斑马纹/悬停背景带 transition: background-color 0.2s，滚动时行不停装卸，
   * 每一行进场都要跑一遍这个过渡 → 每帧都有重绘。滚动时用户根本看不到这点渐变，
   * 停下来 160ms 后恢复动画并回收远离可见区的旧行。
   */
  const SCROLL_IDLE_DELAY = 160;
  let scrollInputPending = false;
  let scrollRevision = 0;
  // 回收只在停滚时做一次实测，并锁住首个可见行的位置，消除缓存高度误差。
  const trimRetainedRows = () => {
    const el = scroller;
    const tbody = refs.tbodyEl.value;
    if (!el || !tbody) return;
    const revision = scrollRevision;
    const data = props.data;
    const viewportTop = el.getBoundingClientRect().top + el.clientTop;
    let anchor: HTMLElement | null = null;
    let anchorTop = 0;
    const rows = tbody.children;
    for (let i = 0; i < rows.length; i++) {
      const row = rows[i] as HTMLElement;
      if (row.dataset.vrow === undefined) continue;
      const dataIndex = Number(row.dataset.vrow);
      const pos = posOfData.get(dataIndex);
      if (pos === undefined) continue;
      const rect = row.getBoundingClientRect();
      if (!anchor && rect.bottom > viewportTop) {
        anchor = row;
        anchorTop = rect.top;
      }
      if (rect.height > 0) {
        metrics.setSize(pos, rect.height);
        measured.set(dataIndex, rect.height);
      }
    }
    // 已包含尚未处理的 RO 高度更新；本次统一按屏幕锚点补偿，不再重复累加。
    pendingScrollAdjust = 0;
    trimWindow = true;
    measureRange();
    refreshSpacers();
    nextTick(() => {
      // 用户重新操作或数据已换掉时，不用旧锚点拉回滚动位置。
      if (scroller !== el || revision !== scrollRevision || props.data !== data || !anchor?.isConnected) return;
      const shift = anchor.getBoundingClientRect().top - anchorTop;
      if (Math.abs(shift) >= SIZE_EPSILON) {
        el.scrollTop += shift;
        lastMeasuredTop = el.scrollTop;
      }
    });
  };
  let scrollingTimer: ReturnType<typeof setTimeout> | null = null;
  const markScrolling = () => {
    const el = refs.wrapperEl.value;
    if (!el) return;
    if (!scrollingTimer) el.classList.add('yl-table-scrolling');
    else clearTimeout(scrollingTimer);
    scrollingTimer = setTimeout(() => {
      if (scrollInputPending) { markScrolling(); return; }
      scrollingTimer = null;
      el.classList.remove('yl-table-scrolling');
      // 只有真实滚动停止后才回收旧缓冲；行高测量和补缓冲不会重置空闲计时。
      trimRetainedRows();
    }, SCROLL_IDLE_DELAY);
  };

  const onScroll = () => {
    scrollRevision++;
    scrollInputPending = true;
    scheduleMeasure();
  };

  const attach = () => {
    detach();
    scroller = resolveContainer();
    if (!scroller) return;
    scroller.addEventListener('scroll', onScroll, { passive: true });
    if (!observer) observer = new ResizeObserver(onResize);
    // 容器自身也观察起来：可视高度变了(窗口缩放、抽屉展开)窗口要跟着重算，
    // 不用再单独挂 window resize
    observer.observe(scroller);
    observed.add(scroller);
  };

  const detach = () => {
    if (scroller) scroller.removeEventListener('scroll', onScroll);
    if (observer) observed.forEach((el) => observer!.unobserve(el));
    observed.clear();
    scroller = null;
  };

  /** 换数据之后要把滚动位置归零：新数据行数变了，停在旧位置等于开局就在列表中间 */
  let pendingScrollReset = false;

  /** 挂载 / 换数据之后统一走这一遍：定位容器、量原点、算窗口、登记测量目标 */
  const settle = () => {
    forceWindow = true;
    // spacer td 可能是刚重建出来的新元素(style 是空的)，上次写入的缓存值就不作数了
    lastTopSpacer = -1;
    lastBottomSpacer = -1;
    attach();
    if (pendingScrollReset && scroller) {
      scroller.scrollTop = 0;
      pendingScrollReset = false;
    }
    measureOrigin();
    rebuildColOffsets();
    measureRange();
    measureColumnRange();
    syncObserved();
  };

  /** 换数据源：实测值和窗口全部作废重来 */
  const reset = () => {
    cancelBuffer();
    measured.clear();
    pendingScrollAdjust = 0;
    pendingScrollReset = true;
    rebuildCaches();
    seedWindow();
    nextTick(settle);
  };

  /**
   * 把某一行滚进可视区。校验失败时要用它把第一条出错的行带到用户眼前：
   * 虚拟滚动下出错行很可能压根没渲染，只弹一句"请完善必填项"用户根本找不到是哪一行。
   *
   * @param dataIndex 行在 props.data 里的下标
   * @param offsetTop 目标行离可视区顶部留多少余量，默认 60，免得贴在吸顶表头底下看不见
   */
  const scrollToRow = (dataIndex: number, offsetTop = 60): boolean => {
    const tbody = refs.tbodyEl.value;
    if (!tbody) return false;

    // 没开虚拟滚动时所有行都在 DOM 里，直接让浏览器自己滚过去
    if (!enabled.value) {
      const pos = displayRows.value.findIndex((r) => r.index === dataIndex);
      const el = pos >= 0 ? tbody.querySelectorAll('tr.yl-table-row')[pos] : null;
      if (!el) return false;
      el.scrollIntoView({ block: 'center' });
      return true;
    }

    const pos = posOfData.get(dataIndex);
    if (pos === undefined || !scroller) return false;
    measureOrigin();
    scroller.scrollTop = Math.max(0, originTop + metrics.offsetOf(pos) - offsetTop);
    // 滚完立刻按新位置重算窗口，调用方 nextTick 之后就能拿到这一行的 DOM。
    // 这里是"跳"过去的，跟滞回那套渐进假设不沾边，必须强制重算
    forceWindow = true;
    measureRange();
    return true;
  };

  watch(
    () => props.data,
    () => {
      if (!enabled.value) return;
      reset();
    },
  );

  // 行数增删(比如"添加一行"直接 push，data 引用没变)：已实测的行高还有效，
  // 但尺寸缓存长度变了要重建，窗口和 spacer 也要重算。
  // immediate：种子窗口要赶在首次渲染之前定下来，否则首帧只有一行
  watch(
    () => displayRows.value.length,
    () => {
      if (!enabled.value) return;
      rebuildCaches();
      if (end.value < start.value) seedWindow();
      scheduleMeasure();
    },
    { immediate: true },
  );

  watch(
    () => JSON.stringify(renderColumns.value.map(col => [col._key, colWidth(col)])),
    () => {
      if (!enabled.value) return;
      rebuildColOffsets();
      measureColumnRange();
    },
  );

  onMounted(() => {
    if (!enabled.value) return;
    nextTick(settle);
  });

  onBeforeUnmount(() => {
    cancelBuffer();
    if (frame) cancelAnimationFrame(frame);
    if (scrollingTimer) clearTimeout(scrollingTimer);
    detach();
    observer?.disconnect();
    observer = null;
  });

  return {
    virtualEnabled: enabled,
    visibleRows,
    isColLoaded,
    scrollToRow,
  };
}
