<template>
  <span class="yl-table-switch" :class="{ 'yl-table-switch--pending': pending, 'yl-table-switch--loading': busy }" @click.stop>
    <NSwitch
        :value="visualChecked"
        :size="switchSize"
        :disabled="disabled || pending || busy"
        :loading="busy"
        :rail-style="switchRailStyle"
        :rubber-band="false"
        @update:value="handleSwitchUpdate"
    >
      <template v-if="options.activeText" #checked>{{ options.activeText }}</template>
      <template v-if="options.inactiveText" #unchecked>{{ options.inactiveText }}</template>
    </NSwitch>
  </span>
</template>

<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref, watch } from 'vue';
import type { PropType } from 'vue';
import { NSwitch, useMessage } from 'naive-ui';
import type { SwitchOptions } from './table';
import { getNestedValue } from './helpers';

const props = defineProps({
  row: { type: Object, required: true },
  prop: { type: String, required: true },
  options: { type: Object as PropType<SwitchOptions>, default: () => ({}) },
});
const message = useMessage();
const pending = ref(false), showingSpinner = ref(false);
const resolveFlag = (value?: boolean | ((row: any) => boolean)) => typeof value === 'function' ? value(props.row) : !!value;
const activeValue = computed(() => props.options.activeValue === undefined ? true : props.options.activeValue);
const checked = computed(() => getNestedValue(props.row, props.prop) === activeValue.value);
const visualChecked = ref(checked.value);
const busy = computed(() => showingSpinner.value || resolveFlag(props.options.loading));
const disabled = computed(() => resolveFlag(props.options.disabled)
  || (!props.options.editable && !props.options.beforeChange && !props.options.onChange));
// 原 Switch 的尺寸语义（large/default/small）映射到 naive-ui（large/medium/small）
const switchSize = computed<'small' | 'medium' | 'large'>(() => {
  const size = props.options.size || (props.options.activeText || props.options.inactiveText ? 'large' : 'default');
  return size === 'large' ? 'large' : size === 'small' ? 'small' : 'medium';
});
// 保存期间轨道统一置灰：naive-ui 轨道底色走 CSS 变量，内联 railStyle 覆盖最稳妥
const switchRailStyle = () => (busy.value ? { backgroundColor: 'var(--color-border-strong)' } : {});
let operation = 0;
watch(checked, value => { if (!pending.value) visualChecked.value = value; });
watch([() => props.row, () => props.prop], () => {
  ++operation;
  pending.value = false;
  showingSpinner.value = false;
  visualChecked.value = checked.value;
});
onBeforeUnmount(() => { ++operation; });

const writeValue = (row: any, prop: string, value: any) => {
  const keys = prop.split('.');
  let target = row;
  for (const key of keys.slice(0, -1)) {
    // Vue 3 的响应式对象直接赋值即可（Vue.set 已在 Vue 3 中移除）
    if (target[key] == null) target[key] = {};
    target = target[key];
  }
  target[keys[keys.length - 1]] = value;
};

const change = async (enabled: boolean) => {
  if (pending.value || busy.value || disabled.value) return;
  // 保留本次点击的行，虚拟滚动复用单元格后仍只写回原行。
  const row = props.row, prop = props.prop, options = props.options;
  const previous = getNestedValue(row, prop);
  const active = activeValue.value;
  const value = enabled ? active : (options.inactiveValue === undefined ? false : options.inactiveValue);
  const request = ++operation;
  let accepted = false, failed = false, failure: unknown, reportError = false;
  pending.value = true;
  visualChecked.value = enabled;
  try {
    // 先让圆点完成位移动画，再进入灰色旋转状态并执行保存。
    await nextTick();
    await new Promise<void>(resolve => setTimeout(resolve, 200));
    if (request !== operation) return;
    showingSpinner.value = true;
    await nextTick();
    if (options.beforeChange && await options.beforeChange(row, value) === false) return;
    if (options.onChange && await options.onChange(value, row, previous) === false) {
      failed = true;
      failure = new Error('状态修改未成功');
      return;
    }
    writeValue(row, prop, value);
    accepted = true;
  } catch (error) {
    failed = true;
    failure = error;
    reportError = true;
  } finally {
    if (!accepted && getNestedValue(row, prop) === value) writeValue(row, prop, previous);
    if (request === operation) {
      showingSpinner.value = false;
      pending.value = false;
      visualChecked.value = accepted ? enabled : previous === active;
    }
    if (failed) {
      try {
        if (options.onError) await options.onError(failure, row, value, previous);
        else if (reportError) message.error(failure instanceof Error ? failure.message : '状态修改失败');
      } catch (error) {
        message.error(error instanceof Error ? error.message : '状态修改失败');
      }
    }
  }
};
// NSwitch 的 update:value 声明为 string | number | boolean，本组件只用 true/false
const handleSwitchUpdate = (value: string | number | boolean) => change(Boolean(value));
</script>

<style scoped>
.yl-table-switch { display: inline-flex; vertical-align: middle; }
.yl-table-switch--pending { cursor: not-allowed; }
/* pending 阶段只是禁用点击，不要像原生 disabled 那样把整个开关压暗 */
.yl-table-switch--pending:not(.yl-table-switch--loading) :deep(.n-switch__rail) { opacity: 1; }
/* loading 阶段轨道置灰（底色由 railStyle 内联给出），保持不透明与禁用光标 */
.yl-table-switch--loading :deep(.n-switch__rail) {
  opacity: 1;
  cursor: not-allowed;
}
/* 与 change() 里等待的 200ms 对齐：先让圆点滑到位，再进入保存转圈 */
.yl-table-switch :deep(.n-switch__button) {
  transition: left .2s ease-in-out, max-width .2s ease-in-out, background-color .2s ease-in-out, box-shadow .2s ease-in-out;
}
</style>
