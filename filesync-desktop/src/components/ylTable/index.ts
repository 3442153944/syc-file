import YlTable from "./YlTable.vue"
import type { RowValidateError } from "./composables/useTableValidate"

interface YlTableInstance {
    validate: () => Promise<boolean>
    /**
     * 带明细的全量校验：返回哪一行哪个字段为什么不通过，外加一句拼好的提示语；
     * 第一条出错行会被自动滚到可视区。行数多的表用它，比 validate() 只给 true/false 有用
     */
    validateDetail: (indexes?: number[] | null) => Promise<{ valid: boolean; errors: RowValidateError[]; message: string }>
    validateField: (prop: string) => void
    clearValidate: () => void
    validateSelection: () => Promise<boolean | null>
    validateRow: (row: any) => Promise<boolean | null>
    resetValidation: () => void
    toggleAllSelection: () => void
    clearSelection: () => void
    getSelection: () => any[]
    setSelectionByKeys: (keys: (string | number)[]) => void
    setCurrentRow: (index: number) => void
    clearCurrentRow: () => void
    /** 把某一行滚进可视区(虚拟滚动下会顺带把它渲染出来) */
    scrollToRow: (dataIndex: number, offsetTop?: number) => boolean
    // 排序相关
    setSort: (prop: string, order: 'asc' | 'desc' | null) => void
    clearSort: () => void
    // 展开相关
    toggleExpand: (row: any) => void
    expandRow: (row: any) => void
    collapseRow: (row: any) => void
    expandAll: () => void
    collapseAll: () => void
    isRowExpanded: (row: any) => boolean
}

export { YlTable };
export type { YlTableInstance };
export type {RowValidateError}

export type {
  TableColumnProps, TableAction, RowAction, TableColumnEditProps, TableColumnRenderOptions,
  SwitchOptions, RenderOptions, Pagination, ExpandConfig, ExpandRender, TableProps, AlignType,
  YlFormItemAs, YlAction,
} from './table';
