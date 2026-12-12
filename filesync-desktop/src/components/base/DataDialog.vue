<script setup lang="ts">
// DataDialog：统一弹框（标题 / 宽度 / 底部按钮 / loading）。
// 用法与 naive-ui 一致：v-model:show；confirm/cancel 是语义事件，业务决定关不关。
import { NButton, NModal, NSpace } from 'naive-ui'

withDefaults(defineProps<{
  show: boolean
  title: string
  width?: number
  loading?: boolean
  confirmText?: string
  cancelText?: string
  showFooter?: boolean
  maskClosable?: boolean
}>(), {
  width: 640,
  loading: false,
  confirmText: '确定',
  cancelText: '取消',
  showFooter: true,
  maskClosable: true,
})

const emit = defineEmits<{
  'update:show': [value: boolean]
  confirm: []
  cancel: []
}>()
</script>

<template>
  <n-modal
    :show="show"
    preset="card"
    :title="title"
    :style="{ width: width + 'px', maxWidth: 'calc(100vw - 48px)' }"
    :mask-closable="maskClosable"
    @update:show="(v: boolean) => emit('update:show', v)"
  >
    <slot />

    <template v-if="showFooter" #footer>
      <n-space justify="end">
        <slot name="footer">
          <n-button @click="emit('cancel')">{{ cancelText }}</n-button>
          <n-button type="primary" :loading="loading" @click="emit('confirm')">
            {{ confirmText }}
          </n-button>
        </slot>
      </n-space>
    </template>
  </n-modal>
</template>