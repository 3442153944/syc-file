// 表格的数据侧全量校验。
//
// 虚拟滚动下只有可视窗口的行有真实 DOM，不能依赖表单注册做校验；这里直接拿列配置里的
// 规则对 props.data 全量跑一遍，渲没渲染都一样查得到。校验范围与单元格一致：
// 只查 row.__editable 行、只查带 editProps/required/rules 的列。
//
// 不引 async-validator（那是 iView 的依赖），用本地规则引擎覆盖表格用到的少量规则：
// required / type(string|number|date) / min / max / pattern / validator。
import { type ComputedRef, ref } from 'vue';
import { getEditRules, getNestedValue } from '../helpers';

export interface RowValidateError {
  /** 出错行在 props.data 里的下标 */
  index: number;
  /** 出错字段(列的 prop) */
  prop: string;
  /** 列名，拼提示语用 */
  label: string;
  /** 校验失败原因 */
  message: string;
}

interface YlRule {
  required?: boolean;
  type?: 'string' | 'number' | 'date' | string;
  min?: number;
  max?: number;
  pattern?: RegExp;
  message?: string;
  validator?: (rule: YlRule, value: any, done?: (message?: string) => void) => any;
  [key: string]: any;
}

const isEmpty = (value: any): boolean =>
  value === null || value === undefined || value === '' || (Array.isArray(value) && value.length === 0);

/** 单条规则校验；返回错误文案，null 表示通过。 */
function checkRule(rule: YlRule, value: any): string | null {
  if (typeof rule.validator === 'function') {
    let message: string | null = null;
    const done = (m?: string) => { if (m) message = m; };
    try {
      const result = rule.validator(rule, value, done);
      if (result instanceof Error) return result.message;
      if (typeof result === 'string') return result;
    } catch (error) {
      return error instanceof Error ? error.message : '校验失败';
    }
    return message;
  }

  if (isEmpty(value)) {
    return rule.required ? (rule.message || '必填') : null;
  }

  if (rule.type === 'number' && typeof value !== 'number' && Number.isNaN(Number(value))) {
    return rule.message || '必须为数字';
  }

  if (rule.type === 'date') {
    const parsed = value instanceof Date ? value : new Date(value);
    if (Number.isNaN(parsed.getTime())) return rule.message || '日期格式不正确';
  }

  if (rule.pattern instanceof RegExp && !rule.pattern.test(String(value))) {
    return rule.message || '格式不正确';
  }

  if (rule.type === 'number') {
    if (rule.min != null && Number(value) < rule.min) return rule.message || `不能小于 ${rule.min}`;
    if (rule.max != null && Number(value) > rule.max) return rule.message || `不能大于 ${rule.max}`;
  } else if (typeof value === 'string') {
    if (rule.min != null && value.length < rule.min) return rule.message || `长度不能小于 ${rule.min}`;
    if (rule.max != null && value.length > rule.max) return rule.message || `长度不能大于 ${rule.max}`;
  }

  return null;
}

export function useTableValidate(props: any, renderColumns: ComputedRef<any[]>) {
  /** 行对象 → { 字段: 错误文案 }。用行对象做 key，排序/过滤后下标变了也不会错位。 */
  const cellErrors = ref<Map<any, Record<string, string>>>(new Map());

  function setCellErrors(errors: RowValidateError[], replace: boolean) {
    const next = replace ? new Map<any, Record<string, string>>() : new Map(cellErrors.value);
    errors.forEach((error) => {
      const row = props.data[error.index];
      if (!row) return;
      const record = { ...(next.get(row) || {}) };
      record[error.prop] = error.message;
      next.set(row, record);
    });
    cellErrors.value = next;
  }

  /** 单元格错误文案，供 YlTableCell 标红/提示 */
  const getCellError = (row: any, prop: string): string | undefined =>
    cellErrors.value.get(row)?.[prop];

  /** 用户改动某格后清掉该格错误，不必等下一次全量校验 */
  const clearCellError = (row: any, prop: string) => {
    const record = cellErrors.value.get(row);
    if (!record || !(prop in record)) return;
    const next = new Map(cellErrors.value);
    const copy = { ...record };
    delete copy[prop];
    if (Object.keys(copy).length > 0) next.set(row, copy);
    else next.delete(row);
    cellErrors.value = next;
  };

  const clearErrors = () => {
    cellErrors.value = new Map();
  };

  /** 参与校验的列：带 editProps 的可编辑列，以及带 required / rules 的展示列。 */
  const editableColumns = (): any[] =>
    renderColumns.value.filter((col: any) => col.prop && (col.editProps || col.required || col.rules));

  /**
   * 校验指定行（不传则全量）。返回所有不通过的 { 行下标, 字段, 列名, 原因 }，
   * 空数组表示全部通过。
   */
  const validateRowsData = (indexes?: number[] | null): Promise<RowValidateError[]> => {
    const cols = editableColumns();
    const targets = indexes ?? props.data.map((_: any, i: number) => i);
    const errors: RowValidateError[] = [];

    targets.forEach((index: number) => {
      const row = props.data[index];
      if (!row) return;
      // 非编辑行整行跳过：这类行本来就是纯展示，不该被必填规则拦住
      if (!row.__editable) return;

      cols.forEach((col: any) => {
        const rules: YlRule[] = col.rules || getEditRules(col);
        if (!Array.isArray(rules) || rules.length === 0) return;
        const value = getNestedValue(row, col.prop);
        for (const rule of rules) {
          const message = checkRule(rule, value);
          if (message) {
            errors.push({
              index,
              prop: col.prop,
              label: col.label || col.prop,
              message,
            });
            break;
          }
        }
      });
    });

    setCellErrors(errors, indexes == null);


    return Promise.resolve(errors);


    };



    /** 把错误列表拼成一句能直接弹给用户的话，带上行号，省得用户在几百行里自己找 */
  const describeErrors = (errors: RowValidateError[]): string => {
    if (errors.length === 0) return '';
    const first = errors[0];
    const rest = errors.length - 1;
    const head = `第 ${first.index + 1} 行：${first.message}`;
    return rest > 0 ? `${head}（另有 ${rest} 处未填写/不合法）` : head;
  };

  return { validateRowsData, describeErrors, getCellError, clearCellError, clearErrors };
}