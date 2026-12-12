/**
 * 解析"19990101"/"199901011200"/"19990101120000"这类无分隔符的紧凑日期(时间)输入。
 * iView DatePicker 对这种写法解析不稳定(取决于输入过程中哪次按键恰好命中它自己的格式匹配)，
 * 用在日期控件的 input 事件上实时兜底再尝试一次。
 *
 * isDateTime 决定"多少位才算输入完成"：
 *   - 普通日期(date)：8位(YYYYMMDD)就是完整输入，敲完第8位立刻识别。
 *   - 日期时间(datetime)：8位只是日期部分刚打完，用户很可能接着打时间，这时候如果提前把值
 *     格式化写回，控件会把输入框重绘成"1999-01-01"这种带分隔符的显示，后面继续打的数字就接
 *     不上原来那串连续数字了(正则匹配不到)——所以 datetime 字段要等凑够12位(不含秒)或14位
 *     (含秒)才识别，中途的8位/10位等半成品一律不处理。
 */
export type CompactDateFieldType = 'date' | 'datetime';

export function parseCompactDate(
  raw: string | undefined | null,
  type: CompactDateFieldType = 'date'
): Date | null {
  if (!raw) return null;
  const s = raw.trim();

  if (type === 'datetime') {
    if (/^\d{12}$/.test(s)) {
      const y = s.slice(0, 4), mo = s.slice(4, 6), d = s.slice(6, 8), h = s.slice(8, 10), mi = s.slice(10, 12);
      const date = new Date(`${y}-${mo}-${d}T${h}:${mi}:00`);
      return isNaN(date.getTime()) ? null : date;
    }
    if (/^\d{14}$/.test(s)) {
      const y = s.slice(0, 4), mo = s.slice(4, 6), d = s.slice(6, 8), h = s.slice(8, 10), mi = s.slice(10, 12), se = s.slice(12, 14);
      const date = new Date(`${y}-${mo}-${d}T${h}:${mi}:${se}`);
      return isNaN(date.getTime()) ? null : date;
    }
    return null;
  }

  if (/^\d{8}$/.test(s)) {
    const y = s.slice(0, 4), mo = s.slice(4, 6), d = s.slice(6, 8);
    const date = new Date(`${y}-${mo}-${d}`);
    return isNaN(date.getTime()) ? null : date;
  }

  return null;
}

/** 从 iView DatePicker 的 options.type 判断该按 date 还是 datetime 规则解析("datetimerange"也算datetime) */
export function resolveCompactDateType(optionsType: unknown): CompactDateFieldType {
  return typeof optionsType === 'string' && optionsType.includes('datetime') ? 'datetime' : 'date';
}

/** options.type 是否是区间选择（daterange/datetimerange，也认 old 前缀的变体如 olddaterange） */
export function isRangeType(optionsType: unknown): boolean {
  return typeof optionsType === 'string' && optionsType.toLowerCase().includes('range');
}

/**
 * "olddaterange"/"olddatetimerange" 这种前缀表示调用方要保留老的原生 iView 区间选择器，
 * 不套用新的两段式 + 波浪号 + 数字自动转日期组件(DateRangePicker)。
 */
export function isOldRangeType(optionsType: unknown): boolean {
  return typeof optionsType === 'string' && optionsType.toLowerCase().startsWith('old');
}

/** 去掉 old 前缀，还原成 iView DatePicker 认识的真实 type（daterange/datetimerange） */
export function stripOldRangePrefix(optionsType: unknown): string {
  const t = typeof optionsType === 'string' ? optionsType.toLowerCase() : '';
  return t.startsWith('old') ? t.slice(3) : t;
}
