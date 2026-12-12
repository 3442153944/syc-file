<template>
  <div
      class="yl-table-cell yl-table-cell-header"
      ref="cellRef"
      @mouseenter="mountTip"
      @mouseleave="unmountTip"
      :class="{
        'yl-table-cell-text-overflow': column.textOverflow,
        'yl-table-cell-header-center': resolvedHeaderAlign === 'center',
        'yl-table-cell-header-left': resolvedHeaderAlign === 'left',
        'yl-table-cell-header-right': resolvedHeaderAlign === 'right'
      }"
  >
    <!-- 自定义表头 render -->
    <RenderWrapper
        v-if="typeof column.renderHeader === 'function'"
        :render-fn="renderHeaderFn"
        :column="column"
        :row="null"
        :index="-1"
    />

    <span v-else-if="column.type === '__expand'"></span>

    <NCheckbox
        v-else-if="column.type === 'selection'"
        :indeterminate="isIndeterminate"
        :checked="isAllSelected"
        @update:checked="handleSelectAll"
    />

    <span v-else-if="column.type === 'index'" :class="{ 'yl-table-cell-nowrap': resolveNoWrap(column) }">{{ column.label || '序号' }}</span>

    <template v-else>
      <span
          class="yl-table-header-label"
          :class="{ 'yl-table-header-sortable': column.sortable }"
          @click="column.sortable ? toggleSort(column) : null"
      >
        <NTooltip
            v-if="tipMounted"
            ref="tipRef"
            :show="tipMounted"
            trigger="manual"
            placement="top"
            :max-width="300"
            :keep-alive-on-hover="false"
            :content-style="{ pointerEvents: 'none' }"
        >
          <template #trigger>
            <span :class="{ 'yl-table-cell-nowrap': resolveNoWrap(column) }">
                <span v-if="column.required || column.editProps?.required" class="yl-table-required-star">*</span>
                {{ column.label }}
            </span>
          </template>
          {{ column.label }}
        </NTooltip>
        <span v-else :class="{ 'yl-table-cell-nowrap': resolveNoWrap(column) }">
          <span v-if="column.required || column.editProps?.required" class="yl-table-required-star">*</span>
          {{ column.label }}
        </span>
        <span v-if="column.sortable" class="yl-table-sort-carets">
          <i
              class="yl-table-sort-caret yl-table-sort-caret-up"
              :class="{ 'yl-table-sort-caret-active': sortState.prop === column.prop && sortState.order === 'asc' }"
          ></i>
          <i
              class="yl-table-sort-caret yl-table-sort-caret-down"
              :class="{ 'yl-table-sort-caret-active': sortState.prop === column.prop && sortState.order === 'desc' }"
          ></i>
        </span>
      </span>
    </template>
  </div>
</template>

<script lang="ts" setup>
import { computed, inject, watch } from 'vue';
import { NCheckbox, NTooltip } from 'naive-ui';
import { useTextTooltip } from './composables/useTextTooltip';
import { TableContextKey } from './context';

const props = defineProps({
  column: { type: Object, required: true },
});

const ctx = inject(TableContextKey)!;
const {
  headerAlign: tableHeaderAlign,
  isAllSelected,
  isIndeterminate,
  handleSelectAll,
  resolveNoWrap,
  resolveTooltip,
  sortState,
  toggleSort,
  RenderWrapper,
} = ctx;
// 表头恒 nowrap 后可能被截断，tooltip 只看列级/全局开关即可，不再要求 noWrap（否则截断后看不到完整表头）
const needTooltip = computed(() => resolveTooltip(props.column));
const { cellRef, tipRef, tipMounted, mountTip, unmountTip } = useTextTooltip(needTooltip);
watch(ctx.tooltipCloseSignal, unmountTip);
watch(() => props.column.label, unmountTip);

// 表头对齐优先级：本列 headerAlign > 本列 align > 表级全局 headerAlign（跟 table.ts 里
// TableColumnProps.headerAlign 的文档描述保持一致，之前这里漏读了列级配置，一直只用表级值）
const resolvedHeaderAlign = computed(
    () => props.column.headerAlign || props.column.align || tableHeaderAlign.value
);

const renderHeaderFn = (scope: any, h: any) => props.column.renderHeader(scope, h);
</script>

<style scoped src="./ylTable.css">

</style>
