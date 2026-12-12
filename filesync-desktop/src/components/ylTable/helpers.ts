/**
 * 日期格式化：不引 dayjs，直接用原生 Date，避免为一个 format 增加运行时依赖。
 * 支持自定义 pattern：yyyy/yy、MM（月）、mm（按上下文：紧跟小时或后接秒时是分钟，否则是月）、
 * dd/d、HH/hh/H/h、ss/s，分隔符原样保留。
 * 展示用；写回数据仍保持后端原有格式，见 YlTableCell 的 datePickerValue。
 */
const pad2 = (n: number) => String(n).padStart(2, '0');

const toDateValue = (value: any): Date | null => {
  if (value instanceof Date) return Number.isNaN(value.getTime()) ? null : value;
  if (typeof value === 'number') {
    const d = new Date(value);
    return Number.isNaN(d.getTime()) ? null : d;
  }
  if (typeof value === 'string') {
    const text = value.trim();
    if (!text) return null;
    // 秒/毫秒时间戳
    if (/^\d{10,13}$/.test(text)) {
      const n = Number(text);
      const d = new Date(text.length === 10 ? n * 1000 : n);
      return Number.isNaN(d.getTime()) ? null : d;
    }
    const d = new Date(text.includes('T') ? text : text.replace(/-/g, '/'));
    return Number.isNaN(d.getTime()) ? null : d;
  }
  return null;
};

export const formatDate = (value: any, pattern = 'yyyy-mm-dd'): string => {
  const d = toDateValue(value);
  if (!d) return value == null ? '' : String(value);

  const parts: Array<{ text: string; token: boolean }> = [];
  const tokenRegex = /(yyyy|yy|MM|mm|M|m|dd|d|HH|hh|H|h|ss|s)/g;
  let lastIndex = 0;
  let match: RegExpExecArray | null;
  while ((match = tokenRegex.exec(pattern))) {
    if (match.index > lastIndex) parts.push({ text: pattern.slice(lastIndex, match.index), token: false });
    parts.push({ text: match[0], token: true });
    lastIndex = match.index + match[0].length;
  }
  if (lastIndex < pattern.length) parts.push({ text: pattern.slice(lastIndex), token: false });

  const isHour = (t: string) => /^(HH|hh|H|h)$/.test(t);
  const isSecond = (t: string) => /^(ss|s)$/.test(t);
  const prevToken = (index: number): string => {
    for (let i = index - 1; i >= 0; i--) if (parts[i].token) return parts[i].text;
    return '';
  };
  const nextToken = (index: number): string => {
    for (let i = index + 1; i < parts.length; i++) if (parts[i].token) return parts[i].text;
    return '';
  };

  return parts.map((part, index) => {
    if (!part.token) return part.text;
    switch (part.text) {
      case 'yyyy': return String(d.getFullYear());
      case 'yy': return String(d.getFullYear()).slice(-2);
      case 'MM': return pad2(d.getMonth() + 1);
      case 'M': return String(d.getMonth() + 1);
      case 'mm':
      case 'm': {
        // 紧跟小时或后面是秒 → 分钟；否则按日期里的月处理（兼容 yyyy-mm-dd 和 hh:mm:ss 两种写法）
        const asMinute = isHour(prevToken(index)) || isSecond(nextToken(index));
        const n = asMinute ? d.getMinutes() : d.getMonth() + 1;
        return part.text.length > 1 ? pad2(n) : String(n);
      }
      case 'dd': return pad2(d.getDate());
      case 'd': return String(d.getDate());
      case 'HH':
      case 'hh': return pad2(d.getHours());
      case 'H':
      case 'h': return String(d.getHours());
      case 'ss': return pad2(d.getSeconds());
      case 's': return String(d.getSeconds());
      default: return part.text;
    }
  }).join('');
};

const formatDateValue = (value: any, withTime = false): string =>
  formatDate(value, withTime ? 'yyyy-mm-dd hh:mm:ss' : 'yyyy-mm-dd');

/**
 * 按表头文案估算列宽(px)，配合 TableProps.autoColumnWidth 使用：开了这个开关后，
 * 没显式传 width/minWidth 的列才会走这里自动算，业务代码不用再为一批同类短字段
 * (比如把疫苗基础信息整批塞进表格)逐个手调宽度数字。
 * 中文/全角字符按 20px + 2px 字间距算，英文字母/数字/半角标点按一半宽(10px) + 2px 字间距算，
 * 再加左右 padding。这个估算只在开了 noWrap 时才有意义——没开的话宽度不够表头文字会换行，
 * 不会把列自动撑宽，见 useTableColumns.ts 里调用这个函数的地方。
 */
export const calcAutoColumnWidth = (
  label: unknown,
  opts: { padding?: number; cjkWidth?: number; asciiWidth?: number; spacing?: number; min?: number } = {},
): number => {
  const { padding = 20, cjkWidth = 20, asciiWidth = 10, spacing = 2, min = 60 } = opts;
  const str = String(label ?? '');
  let width = padding;
  for (const ch of str) {
    // 全角范围：中文汉字 + 中文标点(（）、，。：；！？「」【】等) + 全角数字/字母
    const isCjk = /[一-龥　-〿＀-￯]/.test(ch);
    width += (isCjk ? cjkWidth : asciiWidth) + spacing;
  }
  return Math.max(Math.round(width), min);
};

/** 支持点号路径取值，如 'vaccineInfo.specification' */
export const getNestedValue = (obj: any, path: string) => {
  if (!path || !obj) return undefined;
  return path.split('.').reduce((acc, key) => acc?.[key], obj);
};

/** 执行列选择框可能的禁用函数，签名 ({ row }) => boolean */
export const resolveSelectionDisabled = (disabled: any, row: any): boolean => {
  if (typeof disabled === 'function') return !!disabled({ row });
  return !!disabled;
};

/** 解析 actions（支持数组或函数） */
export const resolveActions = (actions: any, row: any, index: number) => {
  return typeof actions === 'function' ? actions({ row, index }) : actions;
};

/** 解析 disabled（支持布尔值或函数） */
export const resolveDisabled = (disabled: any, row: any): boolean => {
  return typeof disabled === 'function' ? disabled(row) : !!disabled;
};

const EMPTY_EVENTS: Record<string, (...args: any[]) => void> = {};
// (行, 列) → 上次算出来的监听器对象。工厂形式的 events 每调一次都会产生一批新函数，
// v-on 绑到的对象一变，Vue 就得把这个控件上的监听器全部解绑重绑；
// 虚拟滚动下这个函数每帧都会被调到，缓存住之后返回同一个对象引用，Vue 直接跳过
const eventsCache = new WeakMap<object, WeakMap<object, { index: number; value: Record<string, (...args: any[]) => void> }>>();

/**
 * 解析编辑控件的事件监听：既可以直接给对象，也可以给一个接收 { row, index } 的工厂函数。
 * 列配置是所有行共用的，需要行上下文时用工厂形式，写法跟 actions/disabled 保持一致。
 * 工厂形式的结果按 (行, 列) 缓存，见上面 eventsCache 的注释。
 * @example events: { 'on-create': (val) => {...} }
 * @example events: ({ row }) => ({ 'on-open-change': (open) => !open && commit(row) })
 */
export const resolveEditEvents = (
  column: any,
  row: any,
  index: number,
): Record<string, (...args: any[]) => void> => {
  const events = column?.editProps?.events;
  if (!events) return EMPTY_EVENTS;
  // 对象形式本来就是稳定引用，直接给回去，不用进缓存
  if (typeof events !== 'function') return events;
  if (!row || typeof row !== 'object' || !column || typeof column !== 'object') {
    return events({ row, index }) || EMPTY_EVENTS;
  }

  let byColumn = eventsCache.get(row);
  if (!byColumn) {
    byColumn = new WeakMap();
    eventsCache.set(row, byColumn);
  }
  const cached = byColumn.get(column);
  // index 变了(排序/增删行导致这一行挪位)要重算，工厂函数拿得到的是 index
  if (cached && cached.index === index) return cached.value;

  const value = events({ row, index }) || EMPTY_EVENTS;
  byColumn.set(column, { index, value });
  return value;
};

/** 下拉选项标准化 */
export const getSelectOptions = (options: any) => {
  const raw = options?.options && Array.isArray(options.options) ? options.options : [];
  return raw.map((opt: any) =>
    typeof opt === 'string' || typeof opt === 'number'
      ? { label: String(opt), value: opt }
      : opt,
  );
};

/**
 * 生成编辑规则
 * - Input: ['change', 'blur']
 * - Select/DatePicker/InputNumber/Switch: 'change'
 */
export const getEditRules = (col: any) => {
  if (col.rules || col.editProps?.rules) return col.rules || col.editProps.rules;

  if (col.required || col.editProps?.required) {
    const as = col.editProps?.as || 'input';
    let checkType = 'string';
    let trigger: string | string[] = ['change', 'blur'];

    switch (as) {
      case 'input-number':
        checkType = 'number';
        trigger = 'change';
        break;
      case 'date':
        checkType = 'date';
        trigger = 'change';
        break;
      case 'select':
        trigger = 'change';
        break;
      case 'switch':
        trigger = 'change';
        break;
    }

    return [{ required: true, type: checkType, message: `${col.label}必填`, trigger }];
  }
  return [];
};

/** 格式化值：内置类型之外，允许直接传日期 pattern（如 'yyyy/mm/dd'、'hh:mm:ss'） */
export const applyFormat = (formatType: string, value: any) => {
  if (value === null || value === undefined || value === '') return '--';
  const formatMap: Record<string, (val: any) => string> = {
    date: (val) => formatDateValue(val),
    datetime: (val) => formatDateValue(val, true),
    time: (val) => formatDate(val, 'hh:mm:ss'),
    amount: (val) => Number(val).toFixed(2),
    price: (val) => Number(val).toFixed(2),
    name: (val) => val,
  };
  if (formatMap[formatType]) return formatMap[formatType](value);
  // 自定义 pattern：至少含一个日期/时间语义 token 才当格式串，避免把 'name' 之类误判
  if (typeof formatType === 'string' && /[yYdDHhSs]/.test(formatType)) {
    return formatDate(value, formatType);
  }
  return value;
};

/**
 * 排序默认比较器：
 * - 两者皆为数字（或可转数字的字符串）时按数值比较
 * - 否则按 zh-CN 本地化字符串比较
 * - null/undefined 排在最前
 */
export const defaultSortCompare = (a: any, b: any): number => {
  const aEmpty = a === null || a === undefined || a === '';
  const bEmpty = b === null || b === undefined || b === '';
  if (aEmpty && bEmpty) return 0;
  if (aEmpty) return -1;
  if (bEmpty) return 1;

  if (typeof a === 'number' && typeof b === 'number') return a - b;

  const na = Number(a);
  const nb = Number(b);
  if (!Number.isNaN(na) && !Number.isNaN(nb)) return na - nb;

  return String(a).localeCompare(String(b), 'zh-CN');
};
