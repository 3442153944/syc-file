<script setup lang="ts">
// DataTable：统一表格表现。默认小尺寸、无外框、斑马纹、空态统一；
// 分页默认客户端 20 条（传 remote + pagination 对象交给服务端分页）。
// 大列表可开 virtualScroll：naive-ui 的表格虚拟滚动要求有界视口，未给 maxHeight 时默认 480。
import { computed, ref } from 'vue'
import { NDataTable, NEmpty } from 'naive-ui'
import type { DataTableColumns, PaginationProps } from 'naive-ui'

const props = withDefaults(defineProps<{
  columns: DataTableColumns<any>
  data: any[]
  loading?: boolean
  rowKey?: (row: any) => string | number
  /** false=不显示分页；对象=透传（remote 分页时传 page/pageSize/itemCount/onUpdatePage） */
  pagination?: PaginationProps | false
  /** 服务端分页时置 true，n-data-table 不再本地切片 */
  remote?: boolean
  emptyText?: string
  scrollX?: number
  /** 固定表体高度（表头滚动固定），不传则随内容 */
  height?: number
  maxHeight?: number
  /** 虚拟滚动（大数据量）；需要 maxHeight 或 height 限定视口 */
  virtualScroll?: boolean
  /** 列很多时虚拟化横向滚动 */
  virtualScrollX?: boolean
  /** 表头也参与虚拟化（列多时） */
  virtualScrollHeader?: boolean
  /** 行高估算值，虚拟滚动用于计算滚动高度 */
  minRowHeight?: number
  /** 行高不固定时按行计算（虚拟滚动） */
  heightForRow?: (row: any, index: number) => number
}>(), {
  loading: false,
  emptyText: '暂无数据',
  remote: false,
  virtualScroll: false,
  virtualScrollX: false,
  virtualScrollHeader: false,
  minRowHeight: 28,
})

const tableRef = ref<InstanceType<typeof NDataTable> | null>(null)

const mergedPagination = computed<PaginationProps | false>(() => {
  if (props.pagination === false) return false
  return {
    pageSize: 20,
    showSizePicker: true,
    pageSizes: [10, 20, 50, 100],
    showQuickJumper: true,
    ...(props.pagination || {}),
  }
})

// 虚拟滚动必须有界：业务只开 virtualScroll 时给一个能用的默认视口。
const resolvedMaxHeight = computed(() => {
  if (props.maxHeight != null) return props.maxHeight
  return props.virtualScroll ? 480 : undefined
})

defineExpose({
  scrollTo: (...args: any[]) => (tableRef.value as any)?.scrollTo?.(...args),
  tableRef,
})
</script>

<template>
  <n-data-table
    ref="tableRef"
    size="small"
    :columns="columns"
    :data="data"
    :loading="loading"
    :row-key="rowKey"
    :pagination="mergedPagination"
    :remote="remote"
    :bordered="false"
    :striped="true"
    :scroll-x="scrollX"
    :max-height="resolvedMaxHeight"
    :style="height ? { height: height + 'px' } : undefined"
    :virtual-scroll="virtualScroll"
    :virtual-scroll-x="virtualScrollX"
    :virtual-scroll-header="virtualScrollHeader"
    :min-row-height="minRowHeight"
    :height-for-row="heightForRow"
    :single-line="false"
  >
    <template #empty>
      <slot name="empty">
        <n-empty :description="emptyText" />
      </slot>
    </template>
  </n-data-table>
</template>