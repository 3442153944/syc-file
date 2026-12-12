import type { VNode } from "vue";

/** 可编辑控件的类型（从 DynamicForm 抽出来，避免跨项目依赖） */
export type YlFormItemAs = 'input' | 'select' | 'date' | 'input-number' | 'switch' | 'textarea' | 'radio-group' | 'checkbox-group' | 'tree-select' | 'time' | 'slider' | 'rate';

export interface YlAction {
  label?: string;
  event?: string;
  type?: string;
  icon?: string;
  disabled?: boolean | ((row: any) => boolean);
  loading?: boolean;
  confirm?: boolean;
  confirmText?: string;
  visible?: boolean;
  alwaysShow?: boolean;
  actions?: YlAction[];
  [key: string]: any;
}
// 请替换为你的实际路径

/**
 * ============================================================================
 * YlTable（editTable）类型定义
 * ============================================================================
 * 组件是「表格 + 内联编辑 + 校验」的一体化封装，列全部通过 `columns` 声明式配置。
 *
 * 最小用法：
 * @example
 * ```vue
 * <YlTable :data="list" :columns="columns" :on-act="onAct" />
 * ```
 * ```ts
 * const columns: TableColumnProps[] = [
 *   { type: 'selection', width: 50 },
 *   { type: 'index', label: '序号', width: 70 },
 *   { label: '姓名', prop: 'name', sortable: true },
 *   { label: '金额', prop: 'amount', format: 'price', align: 'right' },
 *   { label: '操作', fixed: 'right', width: 140, actions: [
 *       { label: '编辑', event: 'edit' },
 *       { label: '删除', event: 'destroy', confirm: true },
 *   ]},
 * ];
 * // 操作按钮统一从 onAct 派发：
 * const onAct = (action, row) => {
 *   if (action.event === 'edit') openEdit(row);
 *   if (action.event === 'destroy') remove(row);
 * };
 * ```
 */

// ================= Enum & Types =================
/**
 * 列类型。
 * - 数据列：不设 type（默认按 prop 取值渲染）
 * - 'selection'：多选列（渲染表头全选框 + 每行复选框，配合 getSelection / onSelectionChange）
 * - 'index'：序号列（显示当前显示顺序的行号，从 1 开始）
 * 'default' / 'expand' / '__' 为内部保留，业务一般用不到。
 */
export enum ETableColumnType {
    Default = "default",
    Selection = "selection",
    Index = "index",
    Expand = "expand",
}
export type TableColumnType = `${ETableColumnType}` | "__";

/** 对齐方式 */
export type AlignType = "left" | "center" | "right";

/**
 * 只读展示列的格式化类型（配合 `format` 使用）。
 * ⚠️ 当前实际生效的仅：date / datetime / amount / price / name；
 *    其中 price 会额外套用红色加粗样式。其余枚举值暂为占位，命中后原样输出。
 * @example { label: '日期', prop: 'createTime', format: 'date' }      // 2026-07-15
 * @example { label: '金额', prop: 'money',       format: 'price' }     // 12.00（红色加粗）
 */
export enum ETableColumnFormat {
    Date = "date",
    Time = "time",
    DateTime = "datetime",
    Amount = "amount",
    Price = "price",
    Phone = "phone",
    IdCard = "idCard",
    Name = "name",
    Age = "age",
}
export type TableColumnFormat = `${ETableColumnFormat}` | (string & {});

/** 对象式 render 的内置渲染器种类（见 TableColumnRenderOptions） */
export enum ETableColumnRenderAs {
    Switch = "switch",
    Icon = "icon",
    Input = "input",
}
export type TableColumnRenderAs = `${ETableColumnRenderAs}`;

// ================= Options =================
/**
 * 函数式 render / editProps.render 收到的上下文。
 * ⚠️ `cellValue` 当前不会被填充；需要单元格值请用 `column.prop` 从 `row` 上自取
 *    （支持点号路径，如 getNestedValue(row, 'a.b.c')）。
 */
export interface RenderOptions {
    row: any;
    column: any;
    /** 保留字段，当前未填充，请从 row 上按 column.prop 自取 */
    cellValue?: any;
    index: number;
}

/**
 * 函数式列渲染：完全接管该列单元格内容，返回 VNode。
 * 【h 的用法】推荐在文件顶部 `import { h } from 'vue'`（Vue 2.7）后直接使用，这也是本项目的通用写法；
 * 组件同时会把 h 作为第二个参数传入作兜底，故 `({ row }, h) => ...` 也可用，两种皆可。
 * @example
 * ```ts
 * import { h } from 'vue';
 * {
 *   label: '状态', prop: 'status',
 *   render: ({ row }) => h('Tag', {
 *     props: { color: row.status === 1 ? 'green' : 'red' }
 *   }, row.status === 1 ? '启用' : '停用'),
 * }
 * ```
 */
export type TableColumnRenderFunction = (options: RenderOptions, h?: any) => any;

export interface SwitchOptions {
    activeText?: string;
    inactiveText?: string;
    activeValue?: any;
    inactiveValue?: any;
    /** 不传交互回调时默认只读；可显式设为 true 仅修改行数据。 */
    editable?: boolean;
    disabled?: boolean | ((row: any) => boolean);
    loading?: boolean | ((row: any) => boolean);
    size?: 'large' | 'small' | 'default';
    /** 切换前确认，返回 false 阻止切换。 */
    beforeChange?: (row: any, nextValue: any) => Promise<boolean> | boolean;
    /** 保存新值；成功后表格写回行字段，返回 false 或抛错则保持原值。 */
    onChange?: (value: any, row: any, previousValue: any) => Promise<boolean | void> | boolean | void;
    /** 保存返回 false 或抛错后触发；组件已自动恢复原状态。 */
    onError?: (error: unknown, row: any, attemptedValue: any, previousValue: any) => Promise<void> | void;
}

/**
 * 对象式 render：用内置渲染器做只读展示，无需自己写 h。
 * - as: 'icon'   —— 渲染 Icon，图标 type 取自 row[prop]，options 透传给 Icon
 * - as: 'switch' —— 默认只读；配置 onChange 或 beforeChange 后允许切换，支持异步保存及失败回退
 * @example { label: '图标', prop: 'iconType', render: { as: 'icon', options: { size: 18 } } }
 * @example { label: '启用', prop: 'enabled', render: { as: 'switch' } }
 * @example { prop: 'status', render: { as: 'switch', options: { activeValue: 1, inactiveValue: 0, onChange: (value, row) => saveStatus(row.id, value) } } }
 */
export interface TableColumnRenderOptions {
    as: TableColumnRenderAs;
    options?: SwitchOptions | any;
}

/**
 * 内联编辑配置。列上声明 editProps 后，当「该行 row.__editable === true」时，
 * 单元格切换为对应表单控件并纳入校验（校验路径 tableData.{行下标}.{prop}）。
 * @example
 * ```ts
 * // 数据行需自行打标：row.__editable = true 才进入编辑态
 * { label: '数量', prop: 'qty', editProps: { as: 'input-number', required: true, options: { min: 0 } } }
 * { label: '类型', prop: 'type', editProps: { as: 'select', required: true,
 *     options: { options: [{ label: '甲', value: 1 }, { label: '乙', value: 2 }] } } }
 * { label: '日期', prop: 'date', editProps: { as: 'date' } }
 * { label: '启用', prop: 'on',   editProps: { as: 'switch' } }
 * ```
 * 校验规则：未显式传 rules 时，required 会按控件类型自动生成（input 触发 change+blur，
 * select/date/input-number/switch 触发 change）。也可用 rules 完全自定义。
 */
export type TableColumnEditProps<T extends YlFormItemAs = YlFormItemAs> = {
    /** 控件类型：'input'(默认) | 'select' | 'date' | 'input-number' | 'switch' */
    as?: T;
    labelKey?: string;
    /** 透传给底层控件的 props；select 的可选项放在 options.options 里 */
    options?: any; // 对齐 FormItemOptionsMap
    /**
     * 透传给底层控件的事件监听（跟 DynamicForm 的 `item.events` 一个写法），
     * 用于 props 表达不了的交互，例如 select 开了 allow-create 后要接 `on-create` 拿到手输的新值。
     * 列配置是所有行共用的，需要行上下文时写成工厂函数（跟 actions/disabled 一致）。
     * @example events: { 'on-create': (val) => {...} }
     * @example events: ({ row }) => ({ 'on-open-change': (open) => !open && commit(row) })
     */
    events?:
        | Record<string, (...args: any[]) => void>
        | ((ctx: { row: any; index: number }) => Record<string, (...args: any[]) => void>);
    /** 是否必填（会自动生成必填规则） */
    required?: boolean;
    /** 自定义校验规则，优先级高于 required 自动规则 */
    rules?: any[];
    plain?: boolean;
    render?: (options: RenderOptions) => any;
    /** 是否禁用该编辑控件；需要按行判断时接收当前行。 */
    disabled?: boolean | ((row: any) => boolean);
};

// ================= Column Config =================
export interface RowAction extends YlAction {
    visible?: boolean;
    loading?: boolean;
    load?: () => Promise<Array<YlAction>>;
    actions?: Array<YlAction>;
}

/**
 * 行操作按钮配置。放在列的 `actions` 上，点击后统一通过表格的 `onAct(action, row)` 派发。
 * @example
 * ```ts
 * { label: '操作', fixed: 'right', width: 160, actions: [
 *     { label: '编辑', event: 'edit' },
 *     { label: '停用', event: 'disable', type: 'warning', disabled: (row) => row.status === 0 },
 *     { label: '删除', event: 'destroy', confirm: true, confirmText: '确认删除该记录？' },
 * ]}
 * // 也可传函数按行动态返回按钮：
 * { label: '操作', actions: ({ row }) => row.locked ? [] : [{ label: '编辑', event: 'edit' }] }
 * ```
 */
export interface TableAction {
    /** 宽度不足时仍在操作列显示，不收进更多操作。 */
    alwaysShow?: boolean;
    /** 按钮图标。 */
    icon?: string;
    /** 嵌套操作；自动收起时在菜单中保留父操作名称。 */
    actions?: TableAction[];
    /** 按钮显示的文本 */
    label: string;

    /** 触发的事件名（将通过 onAct 事件派发，如 'edit', 'destroy'） */
    event: string;

    /** iView 按钮的 UI 类型，默认为 'primary' */
    type?: 'default' | 'primary' | 'dashed' | 'text' | 'info' | 'success' | 'warning' | 'error';

    /** 是否可见，默认为 true。设为 false 则直接不渲染该按钮 */
    visible?: boolean;

    /** 是否禁用。支持直接传布尔值，或者传一个接收当前行数据的函数进行动态判断（签名 (row) => boolean） */
    disabled?: boolean | ((row: any) => boolean);

    /** 按钮是否处于加载状态 */
    loading?: boolean;

    /** 是否开启气泡二次确认（注意：如果 event === 'destroy'，此项自动视为 true） */
    confirm?: boolean;

    /** 气泡二次确认的提示语，默认为 '确定执行此操作吗？' */
    confirmText?: string;
}

/**
 * 列配置。渲染优先级（命中其一即止）：
 * 特殊列(type) → customSlot → 编辑态(row.__editable + editProps) → render(函数/对象)
 *   → formatter → actions → format → 默认取 row[prop]。
 */
export interface TableColumnProps {
    /** 自定义单元格具名插槽，插槽参数为 { row, index }，优先于内联编辑和render。 */
    customSlot?: string;
    /** 列类型；数据列不设，多选列 'selection'，序号列 'index' */
    type?: TableColumnType;
    /** 表头标题 */
    label?: string;
    /** 取值字段，支持点号路径（如 'vaccineInfo.spec'） */
    prop?: string;
    /** 列宽（px 或带单位字符串）；固定列/拖拽列建议给数字宽度 */
    width?: string | number;
    /** 最小列宽；拖拽时不会小于此值 */
    minWidth?: string | number;
    /** 是否可排序：true=组件内部客户端排序；'custom'=仅派发 on-sort-change 交由父组件排序 */
    sortable?: boolean | 'custom';
    /**
     * 排序依据（默认取 prop 的值）：字段名或取值函数
     * @example sortBy: 'createTime'
     * @example sortBy: (row) => new Date(row.createTime).getTime()
     */
    sortBy?: string | ((row: any) => any);
    /**
     * 自定义比较器，优先级高于 sortBy，签名 (a, b) => number（a、b 为整行数据）
     * @example sortMethod: (a, b) => a.name.localeCompare(b.name, 'zh-CN')
     */
    sortMethod?: (a: any, b: any) => number;
    /**
     * 接管单元格渲染：
     * - 函数式：({ row, column, index }) => VNode（h 从 'vue' 导入直接用），完全自定义（见 TableColumnRenderFunction）
     * - 对象式：{ as: 'icon' | 'switch', options }，用内置渲染器只读展示（见 TableColumnRenderOptions）
     * @example import { h } from 'vue';  render: ({ row }) => h('a', { on: { click: () => open(row) } }, row.name)
     * @example render: { as: 'switch' }
     */
    render?: TableColumnRenderOptions | TableColumnRenderFunction;
    /**
     * 行操作按钮列：数组或「(({row,index}) => 按钮数组)」的函数形式。
     * 点击统一走表格 onAct(action, row)。见 TableAction。
     */
    actions?: TableAction[] | ((data: { row: any; index: number }) => TableAction[]);
    /** 单元格内容水平对齐，默认 center */
    align?: AlignType;
    /** 表头对齐（不设则跟随列 align；全局默认见 TableProps.headerAlign） */
    headerAlign?: AlignType;
    /** 该列文本溢出时是否显示 tooltip（不设则跟随全局 TableProps.tooltip / noWrapTooltip） */
    tooltip?: boolean;
    /** 固定列：'left' | 'right'（true 等价 'left'），自动计算 sticky 偏移与阴影 */
    fixed?: "left" | "right" | boolean;
    /** 内联编辑配置，见 TableColumnEditProps */
    editProps?: TableColumnEditProps;
    /** 只读格式化类型，见 ETableColumnFormat；也可直接写日期 pattern（如 'yyyy/mm/dd'、'hh:mm:ss'） */
    format?: TableColumnFormat;
    /**
     * 日期展示格式，优先级高于 format。支持 yyyy/yy、MM、mm、dd、HH/hh、ss 等 token，
     * 例如 'yyyy-mm-dd'、'yyyy/mm/dd'、'hh:mm:ss'、'yyyy-mm-dd hh:mm:ss'。
     * 只影响展示，写回后端时仍保持原值的格式（字符串/时间戳/Date 不变）。
     */
    dateFormat?: string;
    /** 是否显示该列，false 则整列不渲染，默认 true */
    visible?: boolean;
    /** 附加到 th/td 上的自定义 class */
    className?: string;
    /** 无值时的占位文案，默认 '--' */
    emptyText?: string;
    /** 表头是否显示必填红星（编辑列 editProps.required 也会显示） */
    required?: boolean;
    /**
     * 多级表头：子列数组。父列只作分组表头（自动算 colspan/rowspan），
     * 叶子列才是真正的数据列。
     * @example
     * { label: '联系方式', children: [
     *     { label: '手机', prop: 'phone' },
     *     { label: '邮箱', prop: 'email' },
     * ]}
     */
    children?: TableColumnProps[];
    /**
     * 简单值格式化：(row) => 展示值。比 render 轻量，适合纯文本拼接。
     * @example formatter: (row) => `${row.year}年${row.month}月`
     */
    formatter?: (row: any) => any;
    /** 溢出处理：'ellipsis' 省略号 | 'clip' 裁剪 */
    textOverflow?: 'ellipsis' | 'clip';
    /**
     * 禁用「该行的多选框」（仅对 type:'selection' 列有意义）。
     * 函数签名为 ({ row }) => boolean（注意入参是 { row } 对象）。
     * 被禁用的行会在「全选」时被自动跳过。
     * @example { type: 'selection', disabled: ({ row }) => row.status === 'locked' }
     */
    disabled?: boolean | ((ctx: { row: any }) => boolean);
    /** 该列是否不换行（单行 + 省略号），不设则跟随全局 TableProps.noWrap */
    noWrap?: boolean
    /**
     * 自定义表头渲染，返回 VNode，优先级高于默认 label。h 同样推荐 `import { h } from 'vue'` 直接用。
     * @example
     * import { h } from 'vue';
     * renderHeader: ({ column }) => h('span', [
     *   column.label,
     *   h('Tooltip', { props: { content: '这是说明' } }, [h('Icon', { props: { type: 'ios-help-circle' } })]),
     * ])
     */
    renderHeader?: (data: { column: any; row: null; index: number }, h?: any) => VNode | VNode[]
    /** 列级列宽是否可拖拽；不设则跟随表级 resizable（默认开启），设 false 单独关闭本列 */
    resizable?: boolean
}

// ================= Pagination & Table Props =================
/** 分页信息（受控，配合 onPaginate 使用） */
export interface Pagination {
    /** 当前页码（从 1 开始） */
    pageNumber: number;
    /** 每页条数 */
    pageSize: number;
    /** 总条数 */
    total: number;
}

/**
 * 展开行「声明式」配置（推荐）：直接用子表展示 row 上的明细数组，无需手写 render。
 * @example
 * ```ts
 * expandConfig: {
 *   dataProp: '_details',                        // 明细数组取自 row._details
 *   title: (row) => `${row.name} 的耗材明细`,
 *   columns: [
 *     { label: '名称', prop: 'itemName' },
 *     { label: '数量', prop: 'qty', align: 'right' },
 *   ],
 *   onAct: (action, subRow, parentRow) => { /* 子表按钮回调，第三参为父行 *\/ },
 *   tableProps: { border: true, stripe: true },
 * }
 * ```
 */
export interface ExpandConfig {
    /** 展开区标题：字符串或根据 row 动态计算 */
    title?: string | ((row: any) => string);
    /** 空态文案 */
    emptyText?: string;
    /** 子表数据来源字段（从 row 上取，比如 '_consumables'） */
    dataProp: string;
    /** 子表列定义（与主表列定义结构一致） */
    columns: TableColumnProps[];
    /** 子表操作事件回调，第三个参数是父行 */
    onAct?: (action: YlAction, subRow: any, parentRow: any) => void;
    /** 子表选中变化，第二个参数是父行 */
    onSelectionChange?: (selection: any[], parentRow: any) => void;
    /** 其他透传给子表的 props（border、stripe、hideHeader 等） */
    tableProps?: {
        border?: boolean;
        stripe?: boolean;
        hideHeader?: boolean;
        height?: number | string;
        rowClassName?: (row: any, index: number) => string;
        [key: string]: any;
    };
}

/**
 * 展开行「函数式」渲染（灵活，高阶；与 expandConfig 二选一）。h 推荐 `import { h } from 'vue'` 直接用。
 * @example import { h } from 'vue';  expandRender: ({ row }) => h('div', { class: 'p-16' }, row.remark)
 */
export type ExpandRender = (ctx: { row: any; index: number }, h?: any) => any;

export interface TableProps {
    /** 表格数据源（组件内联编辑会直接改写数组内元素，非克隆） */
    data?: any[];
    /** 列配置，见 TableColumnProps */
    columns?: TableColumnProps[];
    /**行内联样式*/
    rowStyle?: (row: any, index: number) => any;
    /** 加载态遮罩 */
    loading?: boolean;
    /** 斑马纹，默认 true */
    stripe?: boolean;
    /** 边框，默认 true */
    border?: boolean;
    /** 表格最大高度（超出滚动，表头/合计行吸附） */
    height?: number | string;
    /** 空数据文案，默认 '暂无数据' */
    emptyText?: string;
    /** 是否高亮当前点击行，默认 false（配合 setCurrentRow / clearCurrentRow） */
    highlightCurrentRow?: boolean;
    /** 是否显示合计行，默认 false */
    showSummary?: boolean;
    /**
     * 合计行自定义计算：返回「以列 prop 为 key」的对象。
     * 不传时默认：首个数据列显示 sumText（默认 '合计'），其余「全列可转数字」的列自动求和。
     * @example
     * ```ts
     * showSummary: true,
     * summaryMethod: ({ columns, data }) => ({
     *   // key 为列的 prop，value 为该列合计单元格显示内容
     *   qty: data.reduce((s, r) => s + Number(r.qty || 0), 0),
     *   amount: data.reduce((s, r) => s + Number(r.amount || 0), 0).toFixed(2),
     *   // 未列出的列显示为空
     * })
     * ```
     */
    summaryMethod?: (data: { columns: any[]; data: any[] }) => object; // iView 规范返回 object
    /**
     * 合并单元格：返回 { rowspan, colspan } 或 [rowspan, colspan]；
     * 其中某项为 0 表示该格被合并、不渲染。rowIndex 为显示序下标，columnIndex 为叶子列下标。
     * @example
     * ```ts
     * // 第一列每两行合并成一格
     * spanMethod: ({ rowIndex, columnIndex }) => {
     *   if (columnIndex === 0) {
     *     return rowIndex % 2 === 0 ? { rowspan: 2, colspan: 1 } : { rowspan: 0, colspan: 0 };
     *   }
     * }
     * ```
     */
    spanMethod?: (data: { row: any; column: any; rowIndex: number; columnIndex: number }) => [number, number] | { rowspan: number; colspan: number };
    /**
     * 行 class：字符串或 (row, index) => string。
     * @example rowClassName: (row) => row.overdue ? 'row-danger' : ''
     */
    rowClassName?: (row: any, index: number) => string;
    /** 分页信息（受控），见 Pagination */
    pagination?: Pagination;
    /** 每页条数可选项，默认 [10, 20, 50, 100] */
    pageSizes?: number[];
    /** 翻页 / 改每页条数回调，入参为新的 Pagination */
    onPaginate?: (pagination: Pagination) => void;
    /** 行单击 */
    onRowClick?: (row: any, index: number) => void;
    /** 行双击 */
    onRowDblclick?: (row: any, index: number) => void;
    /** 多选变化，入参为当前选中行数组 */
    onSelectionChange?: (selection: any[]) => void;
    /** 行操作按钮统一回调，见 TableAction */
    onAct?: (action: YlAction, model: any) => void;
    insertIndex?: boolean;
    /** 表头全局对齐，默认 'center' */
    headerAlign?: AlignType;
    //是否隐藏表头
    hideHeader?: boolean;
    /** 合计行首列文案，默认 '合计' */
    sumText?: string;

    // ========================
    // 展开行相关
    // ========================
    /** 展开行渲染函数（灵活，高阶；与 expandConfig 二选一） */
    expandRender?: ExpandRender;
    /** 展开行声明式配置（推荐；与 expandRender 二选一） */
    expandConfig?: ExpandConfig;
    /** 受控的展开行 key 数组；未传时使用内部状态 */
    expandedKeys?: Array<string | number>;
    /** 行唯一键字段，默认 'id'（展开行、setSelectionByKeys 用它定位行） */
    rowKey?: string;
    /** 展开状态变化事件 */
    onExpandChange?: (expandedKeys: Array<string | number>, row: any) => void;
    /**
     * 单元格 class，签名: ({ row, column, rowIndex, columnIndex }) => string。
     * @example cellClassName: ({ column, row }) => column.prop === 'amount' && row.amount < 0 ? 'cell-red' : ''
     */
    cellClassName?: (data: { row: any; column: any; rowIndex: number; columnIndex: number }) => string;
    /** 分页相关 */
    /** 是否显示总条数 */
    showTotal?: boolean;
    /** 是否显示电梯 */
    showElevator?: boolean;
    /** 是否显示大小选择器 */
    showSizer?: boolean;
    /** 用"上一页 [输入框]/总页数 下一页"紧凑写法代替一排页码按钮，窄容器用 */
    simplePager?: boolean;
    /**
     * 行级 render：整行接管。返回 VNode 则整行渲染为一个跨列单元格；返回 null 走默认列渲染。
     * 适合「分组标题行 / 整行提示」等场景。
     * @example
     * ```ts
     * import { h } from 'vue';
     * rowRender: ({ row }) => row._isGroupHeader
     *   ? h('div', { class: 'group-title' }, row.groupName)
     *   : null   // 普通行返回 null，继续走各列默认渲染
     * ```
     */
    rowRender?: (ctx: { row: any; index: number }) => any;
    /**表格全局行为，是否开启tooltip*/
    tooltip?: boolean
    /** 默认 true：表格统一处理文本、render 和插槽的不换行及溢出省略；false 时由页面控制。列级 noWrap 优先。 */
    noWrap?: boolean
    /**
     * 跳过全站表格对齐扫描(tableAlignScan)：全局扫描按"当前可见行"的字数决定整列左/中，
     * 虚拟滚动只渲染可视窗口那十几行，对齐会随滚动跳变。这类表打开本开关，
     * 列对齐完全以列上的 align/headerAlign 为准。
     */
    skipAlignScan?: boolean
    /**
     * 列宽自动计算开关：开启后，没有显式传 width/minWidth 的叶子列按表头文案长度自动估算宽度
     * (中文字符 20px + 2px 字间距，英文/数字/半角标点按一半算，见 helpers.ts calcAutoColumnWidth)。
     * 列上自己传了 width/minWidth 的以外部传的为准，不会被覆盖——批量塞一堆同类短字段列
     * (比如把某个基础信息整批展示出来)时不用再逐个手调宽度数字。建议配合 noWrap 使用，
     * 否则宽度不够时表头文字会换行而不是把列撑宽。
     */
    autoColumnWidth?: boolean
    /**
     * 默认排序（组件挂载时生效）。
     * @example defaultSort: { prop: 'createTime', order: 'desc' }
     */
    defaultSort?: { prop: string; order: 'asc' | 'desc' }
    /**
     * 排序变化回调（prop 为空表示已清除排序）。
     * 用于 sortable:'custom' 的服务端排序：拿到 prop/order 后向后端请求重排数据。
     * @example onSortChange: ({ prop, order }) => reload({ sortField: prop, sortOrder: order })
     */
    onSortChange?: (info: { prop: string; order: 'asc' | 'desc' | null; column: any }) => void
    /** 列宽是否可拖拽，默认开启；列级 resizable === false 可单独关闭 */
    resizable?: boolean
    /**
     * 虚拟滚动。一次性拿回几百上千行、又没法分页的场景才开（比如扫码入库一次带出整张发货单的追溯码），
     * 默认关闭。传 true 用默认参数，也可以传对象微调。
     *
     * 实现是"预测为主、测量为辅"（参考 TanStack Virtual / element-plus dynamic-size-list）：
     * 每帧只读滚动容器的 scrollTop/clientHeight，配合行高前缀和二分出可见区间，
     * 上下各留 bufferRows 行缓冲；只有当前挂载的这十几行进 ResizeObserver，
     * 尺寸真变了才回写，没变静默通过，窗口外的行根本不测量。
     *
     * **需要一个滚动容器**：要么给表格设 height(用表格自带的滚动区)，
     * 要么用 container 指定外层真正在滚的那个元素。两者都没有就滚不起来，虚拟滚动也就不生效。
     *
     * 全选/取值这类数据侧操作不受影响（作用于全量 data，跟渲染无关）；
     * 整表校验 YlTable 会自动改走数据侧，窗口外的行不会被漏掉。
     *
     * 两个不适用场景（见 composables/useVirtualRows.ts 头注释）：
     * 跨行合并 spanMethod、展开行 expandConfig/expandRender。
     * @example virtual: true, height: 420
     * @example virtual: { bufferRows: 8, estimatedRowHeight: 52, container: () => document.querySelector('.ivu-modal-body') }
     */
    virtual?: boolean | {
        /** 可视区上下各预加载的行数，默认 12；附近旧行滚动停止后回收。 */
        bufferRows?: number
        /** 没测量过的行按多高预估(常量，不会被动态改写)，行被渲染到时换成实测值。默认 40 */
        estimatedRowHeight?: number
        /** 是否同时做横向卸载(滚出左右可见范围的列只留空 td)。默认 true */
        columns?: boolean
        /**
         * 真正产生滚动的容器元素。不传就用表格自己的滚动区(需要设 height)。
         * 表格被塞在 Modal/Drawer 里、由外层容器滚动时，把那个元素传进来——
         * 不要让组件自己去猜，遍历祖先判断谁在滚既不可靠又贵
         */
        container?: HTMLElement | (() => HTMLElement | null) | { value: HTMLElement | null }
    }
}
