// 原始色卡：只在这里出现 HEX，业务组件一律消费语义 Token（V1.1）。
// 品牌色阶按主题分别维护，编号仅作主题内索引。

// 浅色品牌色阶
export const brandScale = {
  50: '#EDF7F3',
  100: '#D5EDE4',
  200: '#ACDCCD',
  300: '#7BC6B0',
  400: '#43AA90',
  500: '#168568',
  600: '#11755B',
  700: '#0E624C',
  800: '#0C503F',
  900: '#093D30',
} as const

// 深色品牌色阶（V1.1 独立色卡）
export const brandScaleDark = {
  50: '#142D27',
  100: '#1A4035',
  200: '#235B49',
  300: '#2B7961',
  400: '#329C7E',
  500: '#43BA98',
  600: '#60C9AA',
  700: '#86D9BF',
  800: '#B0E8D6',
  900: '#DDF5EC',
} as const

// 中性色卡：0 最亮 → 900 最暗
export const neutralScale = {
  0: '#FFFFFF',
  50: '#F8FAFC',
  100: '#F4F6F8',
  200: '#EDF0F3',
  300: '#E4E8ED',
  400: '#CBD2DA',
  500: '#94A0AF',
  600: '#64748B',
  700: '#475569',
  800: '#243140',
  900: '#17212D',
} as const

export const neutralScaleDark = {
  0: '#F1F5F9',
  50: '#E2E8F0',
  100: '#94A3B8',
  200: '#78889C',
  300: '#4B5869',
  400: '#465363',
  500: '#303B48',
  600: '#283340',
  700: '#202A35',
  800: '#1B232D',
  900: '#11161D',
} as const

// 功能语义色（V1.1）
export const statusScale = {
  light: {
    success: { base: '#15803D', soft: '#EDF7EF', border: '#B8DFC3', hover: '#16A34A', pressed: '#166534' },
    info: { base: '#2563B5', soft: '#EFF5FC', border: '#BDD4F1', hover: '#3979C6', pressed: '#1D4E91' },
    warning: { base: '#A16207', soft: '#FFF7E6', border: '#F0D49A', hover: '#B77912', pressed: '#854D0E' },
    error: { base: '#C43D4B', soft: '#FDF0F1', border: '#F0BDC3', hover: '#D65360', pressed: '#A52D3A' },
    neutral: { base: '#64748B', soft: '#F1F3F5', border: '#DCE1E7', hover: '#64748B', pressed: '#64748B' },
  },
  dark: {
    success: { base: '#69C995', soft: '#18352C', border: '#285640', hover: '#69C995', pressed: '#69C995' },
    info: { base: '#75AAEE', soft: '#192E46', border: '#2D4C70', hover: '#75AAEE', pressed: '#75AAEE' },
    warning: { base: '#E6B75C', soft: '#392E1B', border: '#66502B', hover: '#E6B75C', pressed: '#E6B75C' },
    error: { base: '#F0808A', soft: '#3D232B', border: '#66353F', hover: '#F0808A', pressed: '#F0808A' },
    neutral: { base: '#94A3B8', soft: '#252E39', border: '#3B4756', hover: '#94A3B8', pressed: '#94A3B8' },
  },
} as const

// 图表分类色：曲线颜色固定表示数据类别，不随负载改变
export const chartScale = {
  light: {
    cpu: '#3979C6',
    memory: '#8B6BC1',
    diskRead: '#159B91',
    diskWrite: '#D28B40',
    upload: '#64748B',
    download: '#28A2CB',
  },
  dark: {
    cpu: '#75AAEE',
    memory: '#B39AE8',
    diskRead: '#48C5BA',
    diskWrite: '#E6B06C',
    upload: '#94A3B8',
    download: '#63C8E8',
  },
} as const

// 文件类型图标色：属于内容标识色，不参与 UI 主题切换
export const fileTypeColors = {
  video: '#7C3AED',
  font: '#7C3AED',
  csv: '#0F766E',
  database: '#0F766E',
  word: '#2F6FEB',
  code: '#2080A0',
  model: '#8B5CF6',
  archive: '#C08A2E',
  powerpoint: '#E8792B',
  text: '#6B7280',
  executable: '#9B2C2C',
  fallback: '#8A8F99',
} as const
// 实色主按钮：深色主题仍用深绿底 + 白字，保证和次级按钮的层级差与文字对比度
export const solidButton = {
  light: { color: '#168568', hover: '#11755B', pressed: '#0E624C', text: '#FFFFFF' },
  dark: { color: '#11755B', hover: '#0E624C', pressed: '#0C503F', text: '#FFFFFF' },
} as const