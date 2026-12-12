// 基础组件层共享类型。与组件分文件，避免 <script setup> 里导出类型。
export interface DataPageQueryField {
  key: string
  label?: string
  as?: 'input' | 'select'
  placeholder?: string
  options?: { label: string; value: any }[]
  width?: number
}

export interface DataPageAction {
  key?: string
  label: string
  type?: 'default' | 'primary' | 'info' | 'success' | 'warning' | 'error'
  disabled?: boolean
  loading?: boolean
  onClick: () => void
}

export interface DataFormField {
  key: string
  label?: string
  as?: 'input' | 'password' | 'textarea' | 'select' | 'switch' | 'number' | 'date' | 'slot'
  options?: { label: string; value: any }[]
  placeholder?: string
  suffix?: string
  min?: number
  max?: number
  disabled?: boolean
  tip?: string
  rules?: any
  /** 多列布局时占几列（配合 columns） */
  span?: number
}

export interface VirtualTableColumn {
  key: string
  title: string
  width?: number | string
  minWidth?: number | string
  maxWidth?: number | string
  align?: 'left' | 'center' | 'right'
  render?: (row: any, index: number) => any
}