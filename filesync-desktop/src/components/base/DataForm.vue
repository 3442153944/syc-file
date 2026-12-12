<script setup lang="ts">
// DataForm：统一表单。支持 fields 配置（参考医疗系统 DynamicForm 的思路：
// 字段声明式描述，业务只关心 key/label/组件类型/校验），也支持默认插槽手写 n-form-item。
import { ref } from 'vue'
import { NButton, NDatePicker, NForm, NFormItem, NGi, NGrid, NInput, NInputNumber, NSelect, NSpace, NSwitch } from 'naive-ui'
import type { FormInst } from 'naive-ui'
import type { DataFormField } from './types'

withDefaults(defineProps<{
  model: Record<string, any>
  fields?: DataFormField[]
  rules?: Record<string, any>
  columns?: number
  labelWidth?: number | string
  labelPlacement?: 'left' | 'top'
  size?: 'small' | 'medium' | 'large'
  showActions?: boolean
  submitText?: string
  cancelText?: string
  loading?: boolean
}>(), {
  fields: () => [],
  columns: 1,
  labelWidth: 110,
  labelPlacement: 'left',
  size: 'small',
  showActions: false,
  submitText: '保存',
  cancelText: '取消',
  loading: false,
})

const emit = defineEmits<{ submit: []; cancel: [] }>()
const formRef = ref<FormInst | null>(null)

// 供弹框「确定」时先校验再提交：校验失败由 n-form 自己标红，不往外抛。
async function validate(): Promise<boolean> {
  if (!formRef.value) return true
  try {
    await formRef.value.validate()
    return true
  } catch {
    return false
  }
}

async function handleSubmit() {
  if (await validate()) emit('submit')
}

defineExpose({ validate, formRef })
</script>

<template>
  <n-form
    ref="formRef"
    :model="model"
    :rules="rules"
    :label-placement="labelPlacement"
    :label-width="labelWidth"
    :size="size"
  >
    <n-grid :cols="columns" :x-gap="16" :y-gap="0" item-responsive>
      <n-gi v-for="f in fields" :key="f.key" :span="f.span || 1">
        <n-form-item :label="f.label" :path="f.key" :rule="f.rules">
          <slot v-if="f.as === 'slot'" :name="f.key" :field="f" :model="model" />
          <template v-else>
            <n-input
              v-if="!f.as || f.as === 'input' || f.as === 'password' || f.as === 'textarea'"
              v-model:value="model[f.key]"
              :type="f.as === 'password' ? 'password' : f.as === 'textarea' ? 'textarea' : 'text'"
              :placeholder="f.placeholder"
              :disabled="f.disabled"
              :autosize="f.as === 'textarea' ? { minRows: 2, maxRows: 6 } : undefined"
              clearable
            />
            <n-input-number
              v-else-if="f.as === 'number'"
              v-model:value="model[f.key]"
              :min="f.min"
              :max="f.max"
              :disabled="f.disabled"
              :placeholder="f.placeholder"
              style="width: 100%"
            >
              <template v-if="f.suffix" #suffix>{{ f.suffix }}</template>
            </n-input-number>
            <n-select
              v-else-if="f.as === 'select'"
              v-model:value="model[f.key]"
              :options="f.options || []"
              :placeholder="f.placeholder"
              :disabled="f.disabled"
              clearable
              filterable
            />
            <n-switch
              v-else-if="f.as === 'switch'"
              v-model:value="model[f.key]"
              :disabled="f.disabled"
            />
            <n-date-picker
              v-else-if="f.as === 'date'"
              v-model:value="model[f.key]"
              type="date"
              :disabled="f.disabled"
              style="width: 100%"
            />
          </template>
          <template v-if="f.tip" #feedback>
            <span class="data-form__tip">{{ f.tip }}</span>
          </template>
        </n-form-item>
      </n-gi>
    </n-grid>

    <slot />

    <div v-if="showActions || $slots.actions" class="data-form__actions">
      <slot name="actions">
        <n-space justify="end">
          <n-button @click="emit('cancel')">{{ cancelText }}</n-button>
          <n-button type="primary" :loading="loading" @click="handleSubmit">
            {{ submitText }}
          </n-button>
        </n-space>
      </slot>
    </div>
  </n-form>
</template>

<style scoped>
.data-form__actions {
  margin-top: 16px;
  padding-top: 12px;
  border-top: 1px solid var(--color-border);
}

.data-form__tip {
  font-size: 12px;
  color: var(--color-text-tertiary);
}
</style>