<template>
  <div class="yl-table" :aria-busy="loading" :data-skip-align-scan="skipAlignScan ? '1' : undefined">
    <!-- iView 的 Spin 靠 fix 自己绝对定位盖住父容器；naive-ui 的 NSpin 没有 fix，
         所以外面套一层定位容器复刻同样的居中遮罩（含 iView fix 自带的半透明白底），
         尺寸仍交给 NSpin 的 size -->
    <div v-if="loading" class="yl-table-loading" style="position: absolute; inset: 0; z-index: 30; display: flex; align-items: center; justify-content: center; background: color-mix(in srgb, var(--color-surface) 90%, transparent);">
      <NSpin size="large" />
    </div>
    <div class="yl-table-content" :class="{ 'yl-table-content-empty': data.length === 0 && !loading }">
      <div
          v-if="data.length === 0 && !loading"
          class="yl-table-empty-overlay"
      >
        <div class="yl-table-empty-content">
          <svg width="80" height="80" viewBox="0 0 80 80" fill="none" xmlns="http://www.w3.org/2000/svg">
            <rect x="12" y="20" width="56" height="46" rx="4" fill="var(--color-border)" stroke="var(--color-border)" stroke-width="1.5"/>
            <rect x="20" y="12" width="40" height="46" rx="4" fill="var(--color-surface-secondary)" stroke="var(--color-border-strong)" stroke-width="1.5"/>
            <line x1="28" y1="26" x2="52" y2="26" stroke="var(--color-border)" stroke-width="1.5" stroke-linecap="round"/>
            <line x1="28" y1="33" x2="52" y2="33" stroke="var(--color-border)" stroke-width="1.5" stroke-linecap="round"/>
            <line x1="28" y1="40" x2="44" y2="40" stroke="var(--color-border)" stroke-width="1.5" stroke-linecap="round"/>
            <circle cx="54" cy="56" r="14" fill="var(--color-primary-soft)" stroke="var(--color-primary-border)" stroke-width="1.5"/>
            <line x1="54" y1="51" x2="54" y2="56" stroke="var(--color-primary)" stroke-width="2" stroke-linecap="round"/>
            <circle cx="54" cy="59.5" r="1.2" fill="var(--color-primary)"/>
          </svg>
          <span>{{ emptyText }}</span>
        </div>
      </div>
      <!-- iView Form → NForm：只保留表单容器角色（model / class / DOM 层级）。
           单元格里的 FormItem 已按 naive-ui 约定换成普通 div，不再注册表单控件，
           校验统一走 useTableValidate 的数据侧校验（见下方 validate 系列方法），不依赖表单注册 -->
      <NForm
          ref="formRef"
          :label-width="0"
          :model="tableFormModel"
          class="yl-table-form"
          :class="{ 'yl-table-form-hide-error-tip': !showErrorTip }"
      >
        <div
            ref="wrapperRef"
            :style="{ maxHeight: height ? `${height}px` : 'auto' }"
            class="yl-table-wrapper"
            :class="{ 'yl-table-wrapper-virtual': virtualEnabled }"
            @scroll.passive="bumpTooltipClose"
            @mouseleave="bumpTooltipClose"
        >
          <table
              ref="innerRef"
              class="yl-table-inner"
              :class="{ 'yl-table-inner-border': border }"
              :style="resizedTableStyle"
          >
            <colgroup>
              <col
                  v-for="(col, i) in renderColumns"
                  :key="`col-${col.prop || col.type || i}`"
                  :width="col._dynWidth != null ? col._dynWidth : (col._flexWidth != null ? col._flexWidth : (col.width || col.minWidth || ''))"
              />
            </colgroup>

            <!-- ============= 表头（支持多级表头 / 列宽拖拽） ============= -->
            <thead v-if="!hideHeader" class="yl-table-thead">
            <tr
                v-for="(headerRow, rowIdx) in headerRows"
                :key="`hr-${rowIdx}`"
            >
              <th
                  v-for="cell in headerRow"
                  :key="`th-${cell.key}`"
                  class="yl-table-th"
                  :data-table-align="cell.col.headerAlign || cell.col.align || undefined"
                  :class="[
                    `yl-table-column-${cell.col.headerAlign || cell.col.align || 'left'}`,
                    cell.col.className,
                    cell.col.type === 'index' ? 'yl-table-th-index' : '',
                    cell.col.fixed ? `mt-sticky-${cell.col.fixed === true ? 'left' : cell.col.fixed}` : ''
                  ]"
                  :colspan="cell.colspan"
                  :rowspan="cell.rowspan"
                  :style="{
                    left: cell.col.fixed === 'left' || cell.col.fixed === true ? `${cell.col._stickyLeft}px` : undefined,
                    right: cell.col.fixed === 'right' ? `${cell.col._stickyRight}px` : undefined
                  }"
              >
                <YlTableHeaderCell :column="cell.col" />
                <span
                    v-if="isResizable(cell.col)"
                    class="yl-table-resize-handle"
                    @mousedown.stop.prevent="onResizeStart($event, cell.col)"
                ></span>
              </th>
            </tr>
            </thead>

            <!-- ============= 数据行 ============= -->
            <tbody v-if="data.length > 0" ref="tbodyRef" class="yl-table-tbody">
            <!-- 虚拟滚动上侧 spacer：撑住窗口上方那些行占的高度。
                 原生 table 靠这个就够了，不用把行改成 position:absolute，
                 列宽对齐/固定列 sticky/吸顶表头全部原样可用。
                 高度不走响应式绑定，由 useVirtualRows 直接写 style——绑 :style 的话
                 每次窗口变化都要走一遍整表的 render/patch，实际结果只是这个 td 高了几十像素。
                 行本身常驻(不按高度 v-if)，免得反复增删节点、还得重新拿 ref -->
            <tr v-if="virtualEnabled" key="mt-virtual-top" class="yl-table-virtual-spacer">
              <td ref="topSpacerTdRef" :colspan="renderColumns.length" class="yl-table-virtual-spacer-td"></td>
            </tr>
            <template v-for="{ row, index, viewIndex } in visibleRows">
              <tr
                  :key="`row-${index}`"
                  class="yl-table-row"
                  :class="[
                  stripe && viewIndex % 2 === 1 ? 'yl-table-row-striped' : '',
                  highlightCurrentRow && currentRowIndex === index ? 'yl-table-row-highlight' : '',
                  typeof rowClassName === 'function' ? rowClassName(row, index) : rowClassName
                ]"
                  :style="rowStyle(row, index)"
                  :data-vrow="virtualEnabled ? index : undefined"
                  @click="handleRowClick(row, index, $event)"
                  @dblclick="handleRowDblclick(row, index, $event)"
                  @contextmenu="handleRowContextmenu(row, index, $event)"
              >
                <!-- 行级 render:整行接管 -->
                <td
                    v-if="rowRender && resolveRowRender(row, index) !== null"
                    :colspan="renderColumns.length"
                    class="yl-table-td yl-table-row-render-td"
                >
                  <RenderWrapper
                      :render-fn="rowRender"
                      :row="row"
                      :index="index"
                      :column="null"
                  />
                </td>
                <template v-else>
                  <template v-for="(col, i) in renderColumns">
                    <td
                        v-if="!isCellHidden(viewIndex, i)"
                        :key="`td-${index}-${col.prop || col.type || i}`"
                        class="yl-table-td"
                        :data-table-align="col.align || undefined"
                        :class="[
                        `yl-table-column-${col.align || 'left'}`,
                        col.className,
                        col.fixed ? `mt-sticky-${col.fixed === true ? 'left' : col.fixed}` : '',
                        col._isLastLeftFixed ? 'mt-sticky-shadow-left' : '',
                        col._isFirstRightFixed ? 'mt-sticky-shadow-right' : '',
                        resolveCellClassName(row, col, index, i) || ''
                      ]"
                        :style="{
                        left: col.fixed === 'left' || col.fixed === true ? `${col._stickyLeft}px` : undefined,
                        right: col.fixed === 'right' ? `${col._stickyRight}px` : undefined
                      }"
                        :rowspan="getSpan(viewIndex, i).rowspan"
                        :colspan="getSpan(viewIndex, i).colspan"
                    >
                      <!-- 滚出左右可见范围的列：td 留着保住列宽/固定列偏移/边框对齐，只卸载单元格内容 -->
                      <!-- display-index 只有序号列真的要用(显示第几行)，其余列传个常量 0：
                           滚动时 viewIndex 每帧都在变，原样透传会让这一行所有单元格的 props 都变、
                           被迫全部 update；传常量之后非序号列的 props 恒定，Vue 直接跳过它们的更新 -->
                      <YlTableCell
                          v-if="isColLoaded(i)"
                          :row="row"
                          :column="col"
                          :index="index"
                          :display-index="col.type === 'index' ? viewIndex : 0"
                      />
                    </td>
                  </template>
                </template>

              </tr>

              <!-- ============= 展开行 ============= -->
              <template v-if="hasExpand && isRowExpanded(row)">
              <tr
                  v-for="(expandContent, expandIndex) in resolveExpandContents(row, index)"
                  :key="`expand-${index}-${expandIndex}`"
                  class="yl-table-expand-row"
              >
                <td
                    :colspan="renderColumns.length"
                    class="yl-table-expand-td"
                    :class="highlightCurrentRow && currentRowIndex === index ? 'yl-table-expand-td-highlight' : ''"
                >
                  <div class="yl-table-expand-content">
                    <RenderWrapper
                        v-if="expandRender"
                        :render-fn="() => expandContent"
                        :row="row"
                        :index="index"
                        :column="null"
                    />

                    <template v-else-if="expandConfig">
                      <div
                          v-if="resolveExpandTitle(row)"
                          class="yl-table-expand-title"
                      >
                        {{ resolveExpandTitle(row) }}
                      </div>
                      <YlSubTable
                          :data="row[expandConfig.dataProp] || []"
                          :columns="expandConfig.columns"
                          :empty-text="expandConfig.emptyText || '暂无数据'"
                          :border="expandConfig.tableProps?.border ?? true"
                          :stripe="expandConfig.tableProps?.stripe ?? true"
                          :hide-header="expandConfig.tableProps?.hideHeader ?? false"
                          :on-act="(act: any, subRow: any) => expandConfig.onAct && expandConfig.onAct(act, subRow, row)"
                          :on-selection-change="(selection: any) => expandConfig.onSelectionChange && expandConfig.onSelectionChange(selection, row)"
                          v-bind="expandConfig.tableProps || {}"
                      />
                    </template>
                  </div>
                </td>
              </tr>
              </template>
            </template>
            <!-- 虚拟滚动下侧 spacer：同上，高度由 useVirtualRows 命令式写入 -->
            <tr v-if="virtualEnabled" key="mt-virtual-bottom" class="yl-table-virtual-spacer">
              <td ref="bottomSpacerTdRef" :colspan="renderColumns.length" class="yl-table-virtual-spacer-td"></td>
            </tr>
            </tbody>

            <!-- ============= 空状态 ============= -->
<!--            <tbody v-else class="yl-table-tbody">-->
<!--            <tr>-->
<!--              <td-->
<!--                  :colspan="renderColumns.length"-->
<!--                  class="yl-table-empty"-->
<!--              >-->
<!--                {{ emptyText }}-->
<!--              </td>-->
<!--            </tr>-->
<!--            </tbody>-->

            <!-- ============= 合计行 ============= -->
            <tfoot v-if="showSummary && data.length > 0" class="yl-table-tfoot">
            <tr class="yl-table-summary-row">
              <td
                  v-for="(col, i) in renderColumns"
                  :key="`summary-${col.prop || col.type || i}`"
                  class="yl-table-summary-td"
                  :class="[
                    `yl-table-column-${col.align || 'left'}`,
                    col.className,
                    col.fixed ? `mt-sticky-${col.fixed === true ? 'left' : col.fixed}` : '',
                    col._isLastLeftFixed ? 'mt-sticky-shadow-left' : '',
                    col._isFirstRightFixed ? 'mt-sticky-shadow-right' : ''
                  ]"
                  :style="{
                    left: col.fixed === 'left' || col.fixed === true ? `${col._stickyLeft}px` : undefined,
                    right: col.fixed === 'right' ? `${col._stickyRight}px` : undefined
                  }"
              >
                <div
                    class="yl-table-cell"
                    :style="{ textAlign: col.align || 'center' }"
                >
                  {{ getSummaryValue(col, i) }}
                </div>
              </td>
            </tr>
            </tfoot>
          </table>
        </div>
      </NForm>
      <div class="yl-table-scrollbar-layer" :style="overlayScroll.layerStyle.value">
      <div
          v-if="overlayScroll.horizontal.value"
          class="yl-table-scrollbar yl-table-scrollbar-x"
          :class="{ 'yl-table-scrollbar-dragging': overlayScroll.dragging.value }"
          :style="{ right: overlayScroll.vertical.value ? '12px' : '2px' }"
          @pointerdown="overlayScroll.seek($event, 'x')"
      >
        <div ref="horizontalThumb" class="yl-table-scrollbar-thumb" :style="overlayScroll.horizontalStyle.value" @pointerdown.stop="overlayScroll.startDrag($event, 'x')" />
      </div>
      <div
          v-if="overlayScroll.vertical.value"
          class="yl-table-scrollbar yl-table-scrollbar-y"
          :class="{ 'yl-table-scrollbar-dragging': overlayScroll.dragging.value }"
          :style="{ bottom: overlayScroll.horizontal.value ? '12px' : '2px' }"
          @pointerdown="overlayScroll.seek($event, 'y')"
      >
        <div ref="verticalThumb" class="yl-table-scrollbar-thumb" :style="overlayScroll.verticalStyle.value" @pointerdown.stop="overlayScroll.startDrag($event, 'y')" />
      </div>
      </div>
    </div>

    <div v-if="pagination" class="yl-table-pagination">
      <template v-if="simplePager">
        <span v-if="showTotal" class="yl-table-pagination__total">共 {{ pagination?.total }} 条</span>
        <!-- iView Page simple → NPagination simple：naive-ui 的 simple 模式自带页码输入，
             但不再渲染每页条数选择器，所以这里保留独立 NSelect（与原模板结构一致） -->
        <NPagination
            simple
            size="small"
            :page="pagination?.pageNumber"
            :page-size="pagination?.pageSize"
            :item-count="pagination?.total"
            @update:page="onPageChange"
        />
        <NSelect
            v-if="showSizer && pagination?.pageSize"
            class="yl-table-pagination__sizer"
            :value="pagination.pageSize"
            :options="pageSizeOptions"
            size="small"
            @update:value="onPageSizeChange"
        />
      </template>
      <!-- iView Page 的分页顺序是 页码 → 跳页输入 → 每页条数；naive-ui 默认把 sizer 放在 jumper 前，
           这里用 display-order 保持原顺序 -->
      <NPagination
          v-else
          size="small"
          :page="pagination?.pageNumber"
          :page-size="pagination?.pageSize"
          :item-count="pagination?.total"
          :page-sizes="pageSizeOptions"
          :show-size-picker="showSizer"
          :show-quick-jumper="showElevator"
          :display-order="['pages', 'quick-jumper', 'size-picker']"
          @update:page="onPageChange"
          @update:page-size="onPageSizeChange"
      >
        <!-- naive-ui 没有 iView Page 的 show-total，改用 prefix 槽输出同样的「共 N 条」 -->
        <template #prefix>
          <span v-if="showTotal" class="yl-table-pagination__total">共 {{ pagination?.total }} 条</span>
        </template>
      </NPagination>
    </div>
  </div>
</template>

<script lang="ts" setup>
import { h, ref, computed, nextTick, onMounted, onUpdated, onBeforeUnmount, provide, useSlots, watch } from 'vue';
// naive-ui 控件（本文件只用到容器/分页/下拉/加载这四类，其余交互在单元格组件里）
import { NForm, NPagination, NSelect, NSpin } from 'naive-ui';
import type { FormInst } from 'naive-ui';
import YlSubTable from './YlSubTable.vue';
import YlTableCell from './YlTableCell.vue';
import YlTableHeaderCell from './YlTableHeaderCell.vue';
import { RenderWrapper } from './RenderWrapper';
import { TableContextKey } from './context';
import {
  getNestedValue,
  resolveSelectionDisabled,
  resolveActions,
  resolveDisabled,
  getSelectOptions,
  resolveEditEvents,
  getEditRules,
  applyFormat,
} from './helpers';
import { useTableColumns } from './composables/useTableColumns';
import { useOverlayScrollbars } from './composables/useOverlayScrollbars';
import { useTableSort } from './composables/useTableSort';
import { useTableSelection } from './composables/useTableSelection';
import { useTableExpand } from './composables/useTableExpand';
import { useTableSummary } from './composables/useTableSummary';
import { useColumnResize } from './composables/useColumnResize';
import { useTableSpan } from './composables/useTableSpan';
import { useVirtualRows } from './composables/useVirtualRows';
import { useTableValidate, type RowValidateError } from './composables/useTableValidate';

// ========================
// Props & Emits
// ========================
const props = defineProps({
  data: { type: Array, default: () => [] },
  columns: { type: Array, default: () => [] },
  loading: { type: Boolean, default: false },
  /**行内联样式*/
  rowStyle: { type: Function, default: () => ({}) },
  stripe: { type: Boolean, default: true },
  border: { type: Boolean, default: true },
  height: { type: [Number, String], default: undefined },
  emptyText: { type: String, default: '暂无数据' },
  highlightCurrentRow: { type: Boolean, default: false },
  rowClassName: { type: [String, Function], default: undefined },
  pagination: { type: Object, default: undefined },
  pageSizes: { type: Array, default: () => [10, 20, 50, 100] },
  onPaginate: { type: Function, default: () => { } },
  onRowClick: { type: Function, default: () => { } },
  onRowDblclick: { type: Function, default: () => { } },
  onRowContextmenu: { type: Function, default: () => { } },
  onSelectionChange: { type: Function, default: () => { } },
  onAct: { type: Function, default: () => { } },
  insertIndex: { type: Boolean, default: true },
  /** 校验失败时是否显示文字提示，默认 false（仅标红边框） */
  showErrorTip: { type: Boolean, default: false },
  //表头对齐行为
  headerAlign: { type: String, default: 'center' },
  //是否隐藏表头
  hideHeader: { type: Boolean, default: false },
  /**
   * 跳过全站表格对齐扫描(tableAlignScan)。
   *
   * 全局扫描按"当前能看到的行"的字数决定整列左/中，虚拟滚动只渲染可视窗口那十几行，
   * 滚动过程中对齐会随可见数据跳变；列内容长度差异大的表(金额、票号)也会被启发式带偏。
   * 这类表把 skipAlignScan 打开，列对齐完全以列上的 align/headerAlign 为准。
   */
  skipAlignScan: { type: Boolean, default: false },
  // ========================
  // 展开行相关
  // ========================
  /** 展开行 render 函数（灵活，高阶） */
  expandRender: { type: Function, default: undefined },
  /** 展开行声明式配置（推荐） */
  expandConfig: { type: Object, default: undefined },
  /** 受控的展开行 key 数组；未传时使用内部状态 */
  expandedKeys: { type: Array, default: () => [] },
  /** row 的唯一键字段，默认 'id' */
  rowKey: { type: String, default: 'id' },
  /** 单元格 className,签名: ({ row, column, rowIndex, columnIndex }) => string */
  cellClassName: { type: Function, default: undefined },
  /** 合并方法,签名: ({ row, column, rowIndex, columnIndex }) => { rowspan, colspan } | [r, c] | undefined */
  spanMethod: { type: Function, default: undefined },
  //合计行相关
  showSummary: { type: Boolean, default: false },
  /** 合计行 render 函数（灵活，高阶） */
  summaryMethod: { type: Function, default: undefined },
  /** 合计行文本 */
  sumText: { type: String, default: '合计' },
  //分页相关
  showTotal: { type: Boolean, default: true },
  //是否显示电梯
  showElevator: { type: Boolean, default: true },
  //是否显示大小选择器
  showSizer: { type: Boolean, default: true },
  // 用"上一页 [输入框]/总页数 下一页"这种紧凑写法代替一排页码按钮，跟 DataPage.vue 的同名 prop 是同一套用法
  simplePager: { type: Boolean, default: false },
  /** 行 render 函数（灵活，高阶） */
  rowRender: { type: Function, default: undefined },
  /**整表换行开关*/
  noWrap: { type: Boolean, default: true },
  /**是否显示不换行提示框*/
  noWrapTooltip: { type: Boolean, default: true },
  /**
   * 列宽自动计算开关：开启后，没有显式传 width/minWidth 的叶子列会按表头文案长度自动估算宽度
   * (中文字符 20px+2px 字间距，英文/数字/半角标点按一半算，见 helpers.ts 的 calcAutoColumnWidth)，
   * 不用再为一批同类短字段列(比如把某个基础信息整批塞进表格)逐个手调宽度数字。
   * 列上如果自己传了 width 或 minWidth，以外部传的为准，不会被自动计算覆盖。
   * 建议配合 noWrap 使用：不开 noWrap 的话，宽度不够时表头文字会换行而不是把列撑宽。
   */
  autoColumnWidth: { type: Boolean, default: false },
  /** 默认排序：{ prop, order: 'asc' | 'desc' } */
  defaultSort: { type: Object, default: undefined },
  /** 排序变化回调（尤其用于 sortable: 'custom' 的服务端排序） */
  onSortChange: { type: Function, default: () => { } },
  /** 列宽是否可拖拽，默认开启；列级 col.resizable === false 可单独关闭 */
  resizable: { type: Boolean, default: true },
  /**
   * 虚拟滚动开关。true 用默认参数，也可以传 { bufferRows, estimatedRowHeight, columns, container } 微调。
   * 一次性拿回几百上千行、又没法分页的场景（比如扫码入库一次带出整张发货单的追溯码）才需要开，
   * 默认关闭。开了必须有滚动容器：给表格设 height，或用 virtual.container 指定外层滚动的元素。
   * 实现见 composables/useVirtualRows.ts。
   */
  virtual: { type: [Boolean, Object], default: false },
});

const emit = defineEmits([
  'on-selection-change',
  'on-row-click',
  'on-row-dblclick',
  'on-row-contextmenu',
  'on-paginate',
  'on-expand-change',
  'on-sort-change',
]);

// ========================
// Refs
// ========================
// 表单容器实例：naive-ui 下表格行不再注册 FormItem，仅保留 NForm 的校验清理入口
type TableFormRef = FormInst | null;
const formRef = ref<TableFormRef>(null);
const currentRowIndex = ref<number>(-1);
// 虚拟滚动：wrapper 是表格自带的滚动区(调用方没另外指定容器时就用它)，
// tbody 是当前挂载行的容器，测量目标从它的子节点里取
const wrapperRef = ref<HTMLElement | null>(null);
const tbodyRef = ref<HTMLElement | null>(null);
// 表格容器可视宽度：喂给 useTableColumns 做「宽屏余量分配」——
// table-layout:fixed 下列总宽小于容器时浏览器会等比拉伸所有列（定宽列也变胖），
// 有了容器宽就能先算好：余量只摊给 minWidth 弹性列，width 定宽列保持声明值
const containerWidth = ref(0);
// 操作列渲染实测宽度（按钮组实宽+36）：公式估算总有几 px 误差，右侧空白要和
// 左侧 cell padding(18px) 对称就得按真实渲染量。key=col._key，值=列宽 px
const actionWidths = ref<Record<string, number>>({});
// 同一数据集的虚拟窗口变小不收窄操作列，防止停滚回收引发列宽和行高变化。
watch(() => props.data, () => { actionWidths.value = {}; });
// .yl-table-inner 的 ref：测量按钮组实际占宽用
const innerRef = ref<HTMLElement | null>(null);
const overlayScroll = useOverlayScrollbars(wrapperRef, innerRef);
const { horizontalThumb, verticalThumb } = overlayScroll;
// 上下占位 td：高度由 useVirtualRows 直接写 style，不参与响应式
const topSpacerTdRef = ref<HTMLElement | null>(null);
const bottomSpacerTdRef = ref<HTMLElement | null>(null);

// ========================
// 表单模型（校验路径基石）
// ========================
const tableFormModel = computed(() => ({
  tableData: props.data,  // 直接引用，不 map 克隆
}));

// ========================
// 功能模块（拆分到 composables，内部通过 hook 组合，不走 prop/emit）
// ========================
const {
  hasExpand,
  isRowExpanded,
  toggleExpand,
  expandRow,
  collapseRow,
  expandAll,
  collapseAll,
  resolveExpandTitle,
} = useTableExpand(props, emit as any);

/** 空展开内容不生成 tr，避免单元格边框和页面展开区样式占高。 */
const hasExpandContent = (content: any): boolean => {
  if (Array.isArray(content)) return content.some(hasExpandContent);
  if (content == null || typeof content === 'boolean') return false;
  if (typeof content === 'string') return content.trim().length > 0;
  if (typeof content === 'number') return true;
  return !content.isComment && !!(content.tag || content.componentOptions || content.text?.trim());
};

const resolveExpandContents = (row: any, index: number): any[] => {
  if (props.expandRender) {
    // 一次渲染只调用一次业务 render，判空和实际展示复用同一结果。
    const content = props.expandRender({ row, index }, h);
    return hasExpandContent(content) ? [content] : [];
  }
  const details = props.expandConfig && row[props.expandConfig.dataProp];
  return Array.isArray(details) && details.length > 0 ? [null] : [];
};

// 列宽拖拽（宽度覆盖喂给列计算）
const { columnWidths, isResizable, onResizeStart } = useColumnResize(props, () => renderColumns.value);

const { renderColumns, headerRows } = useTableColumns(props, hasExpand, columnWidths, containerWidth, actionWidths);

// 手动调宽后总宽跟随列宽总和，避免 width:100% 再次拉伸或挤压其他列。
const resizedTableStyle = computed(() => {
  const columns = renderColumns.value;
  if (!columns.length || columns.some(col => columnWidths.value[col._key] == null)) return {};
  const width = columns.reduce((sum, col) => sum + columnWidths.value[col._key], 0);
  return { width: `${width}px` };
});

const { sortState, toggleSort, setSort, clearSort, displayRows } = useTableSort(props, emit as any);

// 合并单元格
const { getSpan, isCellHidden } = useTableSpan(props, displayRows, renderColumns);

const {
  selectedRows,
  isAllSelected,
  isIndeterminate,
  isRowSelected,
  handleSelectAll,
  handleRowSelect,
  setSelectionByKeys,
} = useTableSelection(props, emit as any, renderColumns);

const { getSummaryValue } = useTableSummary(props, renderColumns);

// 虚拟滚动：只影响"渲不渲染"，不碰 props.data 本身。
// 所以全选/清空选中/取值这些数据侧操作照旧作用于全量数据（useTableSelection 里算的是 props.data），
// 窗口外的行选中状态一样跟着变，只是它此刻没在 DOM 里而已，滚回来自然是勾上的。
// 关掉 virtual 时 visibleRows 就是原样的 displayRows，spacer 高度恒为 0，模板走的是同一条路径
const { virtualEnabled, visibleRows, isColLoaded, scrollToRow } = useVirtualRows(
    props,
    displayRows,
    renderColumns,
    {
      tbodyEl: tbodyRef,
      wrapperEl: wrapperRef,
      topSpacerTdEl: topSpacerTdRef,
      bottomSpacerTdEl: bottomSpacerTdRef,
    },
);

// 数据侧校验：不依赖 DOM，窗口外没渲染的行照样查。
// 开虚拟滚动时 Form.validate() 只能查到已注册的 FormItem(即窗口内那十几行)，等于放行了其余几百行，
// 所以 virtual 打开时校验一律改走这条路，见 useTableValidate.ts
const { validateRowsData, describeErrors, getCellError, clearCellError, clearErrors } = useTableValidate(props, renderColumns);

// ========================
// 列级换行 / 提示 / 单元格 className / 行级 render（依赖 props，留在组件内）
// ========================
const resolveCellClassName = (row: any, col: any, rowIndex: number, columnIndex: number): string => {
  const classes: string[] = [];
  // 表格级别 cellClassName
  const cn = props.cellClassName;
  if (cn) {
    if (typeof cn === 'function') {
      const result = cn({ row, column: col, rowIndex, columnIndex });
      if (result) classes.push(result);
    } else {
      classes.push(String(cn));
    }
  }
  // 列级别 cellClassName
  const colCn = (col as any).cellClassName;
  if (colCn) {
    if (typeof colCn === 'function') {
      const result = colCn(row);
      if (result) classes.push(result);
    } else {
      classes.push(String(colCn));
    }
  }
  return classes.join(' ');
};

/** 列级换行开关 */
const resolveNoWrap = (col: any): boolean => {
  if (col.noWrap !== undefined) return !!col.noWrap;
  return props.noWrap;
};

/** 列级不换行提示框开关 */
const resolveTooltip = (col: any): boolean => {
  if (col.tooltip !== undefined) return !!col.tooltip;
  return props.noWrapTooltip;
};

/** 解析行级 render 结果。返回 null 表示走默认列渲染 */
const resolveRowRender = (row: any, index: number) => {
  if (!props.rowRender) return null;
  const result = props.rowRender({ row, index });
  if (result === null || result === undefined || result === false) return null;
  return result;
};

// ========================
// 行点击事件
// ========================
const handleRowClick = (row: any, index: number, event?: Event) => {
  currentRowIndex.value = index;
  props.onRowClick(row, index, event);
  emit('on-row-click', row, index, event);
};

const handleRowDblclick = (row: any, index: number, event?: Event) => {
  props.onRowDblclick(row, index, event);
  emit('on-row-dblclick', row, index, event);
};

const handleRowContextmenu = (row: any, index: number, event: MouseEvent) => {
  props.onRowContextmenu(row, index, event);
  emit('on-row-contextmenu', row, index, event);
};

// ========================
// 气泡兜底关闭信号
// ========================
// 单元格的 tooltip 靠自己的 mouseenter/mouseleave 开关，但滚动经常把内容从鼠标底下挪走
// 而不产生真正的 mousemove(尤其滚动比鼠标移动快的时候)，浏览器压根不会补发 mouseleave；
// 鼠标离开整个表格区域时，中间那个格子的 mouseleave 同样可能被跳过。这两种情况单靠
// 单元格自己那套监听兜不住，所以在表格层面加一道全局兜底：滚动(rAF 节流)或鼠标离开
// 滚动区就把这个计数器 +1，YlTableCell watch 到变化就强制关掉自己的气泡。
const tooltipCloseSignal = ref(0);
let tooltipCloseScheduled = false;
const bumpTooltipClose = () => {
  if (tooltipCloseScheduled) return;
  tooltipCloseScheduled = true;
  requestAnimationFrame(() => {
    tooltipCloseScheduled = false;
    tooltipCloseSignal.value++;
  });
};
// wrapperRef 自己的 @scroll 只能盯住"表格自己就是滚动容器"这一种情况；调用方用
// virtual.container 指定了外层别的元素在滚时，那个滚动不会经过 wrapperRef。
// scroll 事件不冒泡，只能用捕获阶段在 document 上兜底，才能不管哪层容器在滚都抓得到
onMounted(() => {
  document.addEventListener('scroll', bumpTooltipClose, true);
  // 容器宽度观察（余量分配用）：首帧先读一次，之后只在容器尺寸变化时重读。
  // 初始读取与观察回调都用 clientWidth，保持 padding、滚动条及像素取整口径一致。
  const readWidth = () => {
    if (wrapperRef.value) containerWidth.value = wrapperRef.value.clientWidth;
  };
  readWidth();
  if (typeof ResizeObserver !== 'undefined' && wrapperRef.value) {
    const ro = new ResizeObserver(() => {
      const w = wrapperRef.value?.clientWidth || 0;
      if (w && w !== containerWidth.value) {
        containerWidth.value = w;
      }
    });
    ro.observe(wrapperRef.value);
    onBeforeUnmount(() => ro.disconnect());
  }
});
onBeforeUnmount(() => {
  document.removeEventListener('scroll', bumpTooltipClose, true);
});

// ============ 操作列宽度：渲染后实测回写（保证左右空白各 18 对称） ============
// 公式估算与真实按钮组总有几 px 误差（设 210 实际只需 193 之类）→ 右侧空白忽多忽少。
// 只测按钮自身占宽与真实 CSS 内边距，不把居中/右对齐产生的留白当作 padding。
// 否则测量值依赖当前分配的列宽，回写后又参与下一轮测量，形成列宽反馈。
let measureScheduled = false;
let actionMeasureTimer: ReturnType<typeof setTimeout> | undefined;
let actionMeasureFrame = 0;
// 虚拟窗口连续切换时，操作列实测延后到渲染稳定后，避免逐帧遍历单元格并同步布局。
const requestActionMeasure = () => {
  if (actionMeasureTimer) clearTimeout(actionMeasureTimer);
  if (virtualEnabled.value) {
    actionMeasureTimer = setTimeout(() => {
      actionMeasureTimer = undefined;
      scheduleActionMeasure();
    }, 120);
  } else scheduleActionMeasure();
};
const scheduleActionMeasure = () => {
  if (measureScheduled) return;
  if (!renderColumns.value.some(col => col.actions && col.width == null && columnWidths.value[col._key] == null)) return;
  measureScheduled = true;
  actionMeasureFrame = requestAnimationFrame(() => {
    actionMeasureFrame = 0;
    measureScheduled = false;
    const root = innerRef.value;
    if (!root) return;
    const rows = root.querySelectorAll('tbody tr:not(.yl-table-virtual-spacer)');
    if (!rows.length) return; // 空表不测：保持公式/声明宽兜底
    // 逐列取所有数据行的最大需要宽度，包含各行真实的内边距和边框。
    let changed = false;
    const next = { ...actionWidths.value };
    renderColumns.value.forEach((col, idx) => {
      if (!col.actions || col.width != null || columnWidths.value[col._key] != null) return;
      let colNeed = 0;
      rows.forEach((row) => {
        const cell = row.children[idx];
        const ag = cell && cell.querySelector('.mt-action-group');
        if (!ag) return;
        // 始终测量完整按钮组，避免折叠后的宽度反过来收窄列宽。
        const measureLayer = ag.querySelector('.mt-action-measure');
        const kids = Array.from(measureLayer ? measureLayer.querySelectorAll('[data-measure-action]') : ag.children)
          .filter(child => child.getClientRects().length > 0);
        if (!kids.length) return;
        // 用真实几何（首个按钮左缘→末个按钮右缘），自动包含 flex gap、按钮自带 margin 等，
        // 按 ΣoffsetWidth+gap 估算会少算十几 px 导致右侧空白被压缩
        const first = kids[0].getBoundingClientRect();
        const last = kids[kids.length - 1].getBoundingClientRect();
        const content = cell.querySelector('.yl-table-cell');
        const cellStyle = window.getComputedStyle(cell);
        const contentStyle = content ? window.getComputedStyle(content) : null;
        const pixels = (value: string | undefined) => Number.parseFloat(value || '') || 0;
        const padding = pixels(cellStyle.paddingLeft) + pixels(cellStyle.paddingRight)
          + pixels(contentStyle?.paddingLeft) + pixels(contentStyle?.paddingRight);
        const borders = pixels(cellStyle.borderLeftWidth) + pixels(cellStyle.borderRightWidth);
        colNeed = Math.max(colNeed, Math.ceil(last.right - first.left + padding + borders));
      });
      if (colNeed <= 0) return;
      if (virtualEnabled.value) colNeed = Math.max(next[col._key] || 0, colNeed);
      if (Math.abs((next[col._key] || 0) - colNeed) >= 1) { next[col._key] = colNeed; changed = true; }
    });
    if (changed) actionWidths.value = next;
  });
};
onMounted(() => scheduleActionMeasure());
onUpdated(requestActionMeasure);
onBeforeUnmount(() => {
  if (actionMeasureTimer) clearTimeout(actionMeasureTimer);
  if (actionMeasureFrame) cancelAnimationFrame(actionMeasureFrame);
});

// ========================
// 内部注入上下文（供 YlTableCell / YlTableHeaderCell 使用，避免 prop 逐层透传）
// ========================
const slots = useSlots();
provide(TableContextKey, {
  tableFormModel,
  getNestedValue,
  applyFormat,
  getEditRules,
  getSelectOptions,
  resolveEditEvents,
  resolveActions,
  resolveDisabled,
  resolveSelectionDisabled,
  resolveNoWrap,
  resolveTooltip,
  isAllSelected,
  isIndeterminate,
  handleSelectAll,
  isRowSelected,
  handleRowSelect,
  isRowExpanded,
  toggleExpand,
  sortState,
  toggleSort,
  headerAlign: computed(() => props.headerAlign),
  onAct: (btn: any, row: any) => props.onAct(btn, row),
  getSlot: (name: string) => slots[name],
  RenderWrapper,
  tooltipCloseSignal,
  getCellError,
  clearCellError,

});

// ========================
// 分页
// ========================
// 每页条数选项：naive-ui 的 NSelect / NPagination 都吃 { label, value } 结构，
// 数据来源仍是 props.pageSizes（默认 [10, 20, 50, 100]），文案保持 iView 时代的「N条/页」，
// 不再需要 Option 子标签逐个声明
const pageSizeOptions = computed(() =>
    (props.pageSizes || []).map((size: any) => ({ label: `${size}条/页`, value: size })),
);

const onPageChange = (page: number) => {
  if (props.pagination) {
    const payload = { ...props.pagination, pageNumber: page };
    props.onPaginate(payload);
    emit('on-paginate', payload);
  }
};

const onPageSizeChange = (size: number) => {
  if (props.pagination) {
    const payload = { ...props.pagination, pageSize: size, pageNumber: 1 };
    props.onPaginate(payload);
    emit('on-paginate', payload);
  }
};

/** 手动设置当前高亮行（按索引） */
const setCurrentRow = (index: number) => {
  if (index >= 0 && index < props.data.length) {
    currentRowIndex.value = index;
    const row = props.data[index];
    props.onRowClick(row, index);
    emit('on-row-click', row, index);
  }
};
/** 清除当前高亮行 */
const clearCurrentRow = () => {
  currentRowIndex.value = -1;
};

// ========================
// 校验
// ========================
/**
 * 数据侧校验 + 定位到第一条出错的行。
 *
 * naive-ui 下单元格的 FormItem 已换成普通 div，表格行不再向 NForm 注册任何表单项，
 * 所以 Form.validate() 什么都查不到（会静默放行），真正的判定只能交给
 * validateRowsData 按列规则对数据跑（虚拟滚动窗口外的行同样覆盖）；
 * 跑完靠 scrollToRow 把第一条出错行滚到眼前，让用户看得见问题出在哪。
 *
 * @param indexes 要校验的行下标；不传表示全量
 */
const validateByData = async (indexes?: number[] | null): Promise<{ valid: boolean; errors: RowValidateError[]; message: string }> => {
  const errors = await validateRowsData(indexes);
  if (errors.length === 0) return { valid: true, errors, message: '' };

  // 自动滚到第一条出错行：虚拟模式滚窗口，非虚拟模式直接 scrollIntoView（scrollToRow 内部分支）
  scrollToRow(errors[0].index);
  // 等滚动结果落到 DOM：调用方拿到 errors 后可以直接定位到出问题的行
  await nextTick();
  return { valid: false, errors, message: describeErrors(errors) };
};

/** 校验选中行 */
const validateSelection = (): Promise<boolean | null> => {
  const selection = selectedRows.value;
  if (selection.length === 0) return Promise.resolve(null);

  const selectedIndices = selection.map((row: any) => props.data.indexOf(row)).filter((i: number) => i !== -1);
  // 原来分"虚拟滚动走数据侧 / 普通模式走 FormItem.validateField"两条分支；
  // naive-ui 下没有注册过的 FormItem 可查，两条路合并为数据侧校验，
  // 窗口外没渲染的选中行也能查到（行为与 virtual 模式一致）
  return validateByData(selectedIndices).then((r) => r.valid);
};

/** 校验单行(不依赖勾选框状态，供行内"操作"按钮触发单行提交前校验) */
const validateRow = (row: any): Promise<boolean | null> => {
  const index = props.data.indexOf(row);
  if (index === -1) return Promise.resolve(null);

  // 同 validateSelection：这一行可能不在渲染窗口里，统一走数据侧
  return validateByData([index]).then((r) => r.valid);
};

const resetValidation = () => {
  clearErrors();
  // 表单项已不在 NForm 注册链路上，数据侧校验本身无"已校验态"可清，
  // 这里只保留 NForm 的清理调用，维持原 API 语义
  formRef.value?.restoreValidation();
};

// ========================
// 暴露方法
// ========================
defineExpose({
  // 行内 FormItem 已换成普通 div、不再注册到 NForm，Form.validate() 只会返回"全部通过"，
  // 所以不论开不开虚拟滚动，判定一律走数据侧全量校验
  validate: (): Promise<boolean> => validateByData(null).then((r) => r.valid),
  /**
   * 带明细的校验：除了通过与否，还返回每条错误的行下标/字段/原因，以及一句拼好的提示语
   * （"第 37 行：药品追溯码必填（另有 5 处未填写/不合法）"）。
   * 不管开没开虚拟滚动都是全量数据侧校验，几百行的表用它比 validate() 更有用——
   * 用户看得到是哪一行出的问题，第一条出错行也会被自动滚到眼前。
   */
  validateDetail: (indexes?: number[] | null) => validateByData(indexes),
  // 原来直接转发 iView 的 Form.validateField(prop)；没有注册的表单项后，
  // 这里把 `tableData.<行下标>.<字段>` 解析出行下标，用数据侧规则校验该行对应字段
  validateField: (prop: string) => {
    const matched = /^tableData\.(\d+)\.(.+)$/.exec(prop);
    if (!matched) return Promise.resolve(true);
    const index = Number(matched[1]);
    const field = matched[2];
    return validateRowsData([index]).then((errors) => errors.every((e) => e.prop !== field));
  },
  clearValidate: () => formRef.value?.restoreValidation(),
  validateSelection,
  validateRow,
  resetValidation,
  toggleAllSelection: () => handleSelectAll(!isAllSelected.value),
  clearSelection: () => handleSelectAll(false),
  getSelection: () => [...selectedRows.value],
  setCurrentRow,
  clearCurrentRow,
  setSelectionByKeys,
  /** 把某一行滚进可视区(虚拟滚动下会顺带把它渲染出来)，定位/跳转用 */
  scrollToRow,
  // 排序相关
  setSort,
  clearSort,
  // 展开相关
  toggleExpand,
  expandRow,
  collapseRow,
  expandAll,
  collapseAll,
  isRowExpanded,
});
</script>

<style scoped src="./ylTable.css"></style>
