# filesync-desktop 前端约定

本文件是本目录的长期约定，改动前先看这里；与用户当次指令冲突时以用户指令为准。

## 目录与拆分

页面/组件需要拆子组件或抽离逻辑时，在同级新建同名文件夹：

```text
Xxx.vue
Xxx/
├── index.ts        # 统一导出
├── components/     # 子组件
└── composables/    # TS 逻辑（useXxx.ts）
```

- 拼写固定为 `composables`、`components`，不写 `composeables`。
- 单文件不超过 1000 行，尽量更小；超出就按功能拆分。
- 较大组件的逻辑必须抽到 `composables`；很轻的组件允许内联。
- 非内部组件之间禁止 `provide/inject`；组件内部实现（如表格的 context）可以保留。
- 所有全局依赖显式 import，不依赖自动导入。

## UI / 主题

- 只用 `naive-ui` + `@vicons/*`；禁止引入 Element Plus 或其他组件库。
- 图标必须用组件（`@vicons/fa`），禁止字符串、emoji 或文本符号当图标。
- 业务组件只消费语义 Token（`--color-*`），不写 HEX/RGB；主题定义集中在 `src/styles/theme`。
- 主题数据流：`palette → light/dark → naive / CSS 变量 / chart`。
- 支持 `light / dark / system`，切换时同步 `html.dark`、`color-scheme` 和原生窗口 `setTheme`。
- 间距/字号标准：
  - 页面内边距 24px，卡片间距 16px，卡片内边距 16px，卡片圆角 6–8px；
  - 正文 14px，辅助文字 12px；
  - 核心指标 26–28px、字重 600；
  - 列表行高 40–48px；
  - 进度条高度 5–6px。
- 图表颜色统一走 `getChartTheme()` / 分类色板，不在图表组件里写死颜色。

## 表格

- 统一表格组件为 `src/components/ylTable`（原生 table + naive-ui 控件 + 虚拟滚动）。
- 新页面优先接入 `YlTable`；存量 `n-data-table` 逐步迁移，迁移时保持列配置和交互一致。

## 验证

- 前端改动后用 `vue-tsc --noEmit` 做类型检查。
- 是否 build、何时起 dev 由用户决定，不擅自 build。
