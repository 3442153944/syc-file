<script setup lang="ts">
// DataPage：统一列表页骨架 —— 标题 / 查询条件 / 操作按钮 / 内容 / 分页。
// 设计参考（医疗系统 DataPage）：查询区与操作区一横排、内容插槽自适应高度、
// 分页统一在页脚；业务页只声明 queryFields 与 actions，不再自己拼容器和分页。
import { computed } from 'vue'
import { NButton, NForm, NFormItem, NInput, NPagination, NSelect, NSpace, NSpin } from 'naive-ui'
import type { DataPageAction, DataPageQueryField } from './types'

const props = withDefaults(defineProps<{
  title?: string
  subtitle?: string
  loading?: boolean
  queryFields?: DataPageQueryField[]
  queryModel?: Record<string, any>
  queryText?: string
  resetText?: string
  actions?: DataPageAction[]
  showPagination?: boolean
  total?: number
  page?: number
  pageSize?: number
  pageSizeOpts?: number[]
}>(), {
  loading: false,
  queryFields: () => [],
  queryModel: () => ({}),
  queryText: '查询',
  resetText: '重置',
  actions: () => [],
  showPagination: false,
  total: 0,
  page: 1,
  pageSize: 20,
  pageSizeOpts: () => [10, 20, 50, 100],
})

const emit = defineEmits<{
  query: []
  reset: []
  action: [action: DataPageAction]
  'update:page': [page: number]
  'update:pageSize': [size: number]
}>()

const showQuery = computed(() => props.queryFields.length > 0 || !!slots.query)
const showPage = computed(() => props.showPagination || props.total > 0)
const slots = defineSlots<{
  title?: () => any
  query?: () => any
  actions?: () => any
  default?: () => any
  footer?: () => any
}>()

const totalText = (total: number) => `共 ${total} 条`

function act(a: DataPageAction) {
  emit('action', a)
  a.onClick?.()
}
</script>

<template>
  <section class="data-page">
    <header class="data-page__header">
      <div v-if="title || subtitle || $slots.title" class="data-page__heading">
        <h2 class="data-page__title"><slot name="title">{{ title }}</slot></h2>
        <span v-if="subtitle" class="data-page__subtitle">{{ subtitle }}</span>
      </div>

      <div class="data-page__bar">
        <div v-if="showQuery" class="data-page__query">
          <n-form inline label-placement="left" :show-feedback="false" size="small">
            <n-form-item v-for="f in queryFields" :key="f.key" :label="f.label">
              <n-input
                v-if="!f.as || f.as === 'input'"
                v-model:value="queryModel[f.key]"
                :placeholder="f.placeholder || '请输入'"
                :style="{ width: (f.width || 200) + 'px' }"
                clearable
                @keyup.enter="emit('query')"
              />
              <n-select
                v-else
                v-model:value="queryModel[f.key]"
                :options="f.options || []"
                :placeholder="f.placeholder || '请选择'"
                :style="{ width: (f.width || 200) + 'px' }"
                clearable
                filterable
              />
            </n-form-item>
            <n-form-item>
              <n-space :size="8">
                <n-button type="primary" :loading="loading" @click="emit('query')">
                  {{ queryText }}
                </n-button>
                <n-button @click="emit('reset')">{{ resetText }}</n-button>
              </n-space>
            </n-form-item>
          </n-form>
          <slot name="query" />
        </div>

        <n-space v-if="actions.length || $slots.actions" :size="8" class="data-page__actions">
          <slot name="actions">
            <n-button
              v-for="a in actions"
              :key="a.key || a.label"
              size="small"
              :type="a.type || 'default'"
              :disabled="a.disabled"
              :loading="a.loading"
              @click="act(a)"
            >
              {{ a.label }}
            </n-button>
          </slot>
        </n-space>
      </div>
    </header>

    <n-spin :show="!!loading">
      <div class="data-page__body">
        <slot />
      </div>
    </n-spin>

    <footer v-if="showPage || $slots.footer" class="data-page__footer">
      <slot name="footer">
        <n-pagination
          v-if="showPage"
          size="small"
          :page="page"
          :page-size="pageSize"
          :item-count="total"
          :page-sizes="pageSizeOpts"
          show-size-picker
          show-quick-jumper
          :show-total="totalText"
          @update:page="(p: number) => emit('update:page', p)"
          @update:page-size="(s: number) => emit('update:pageSize', s)"
        />
      </slot>
    </footer>
  </section>
</template>

<style scoped>
.data-page {
  height: 100%;
  display: flex;
  flex-direction: column;
  background: var(--color-surface);
  border-radius: 8px;
  box-shadow: 0 1px 4px rgba(0, 0, 0, 0.05);
}

.data-page__header {
  padding: 16px 16px 8px;
  border-bottom: 1px solid var(--color-border);
}

.data-page__heading {
  display: flex;
  align-items: baseline;
  gap: 10px;
  margin-bottom: 12px;
  min-width: 0;
}

.data-page__title {
  margin: 0;
  font-size: 16px;
  font-weight: 600;
  color: var(--color-text-primary);
  white-space: nowrap;
}

.data-page__subtitle {
  font-size: 12px;
  color: var(--color-text-tertiary);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.data-page__bar {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
}

.data-page__query {
  flex: 1;
  min-width: 0;
}

.data-page__actions {
  margin-left: auto;
}

.data-page__body {
  flex: 1;
  min-height: 0;
  padding: 12px 16px;
  overflow: auto;
}

.data-page__footer {
  display: flex;
  justify-content: flex-end;
  padding: 10px 16px;
  border-top: 1px solid var(--color-border);
}
</style>