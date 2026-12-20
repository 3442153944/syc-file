// 统一基础组件层：页面骨架 / 表格 / 表单 / 弹框。
// 目的不是替代 naive-ui，而是固定一套表现和交互约定，业务页不再各写各的容器与分页。
export { default as DataPage } from './DataPage.vue'
export { default as DataTable } from './DataTable.vue'
export { default as DataForm } from './DataForm.vue'
export { default as DataDialog } from './DataDialog.vue'
export type { DataPageQueryField, DataPageAction, DataFormField } from './types'