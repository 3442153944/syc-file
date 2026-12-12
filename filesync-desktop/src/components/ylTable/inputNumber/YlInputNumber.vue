<template>
  <div :class="wrapClasses">
    <div v-if="controls && !controlsOutside" class="ivu-input-number-handler-wrap">
      <a
          :class="['ivu-input-number-handler', 'ivu-input-number-handler-up', { 'ivu-input-number-handler-up-disabled': upDisabled }]"
          @click="up"
      >
        <span class="ivu-input-number-handler-up-inner" @click="preventDefault"><NIcon :size="10"><CaretUp/></NIcon></span>
      </a>
      <a
          :class="['ivu-input-number-handler', 'ivu-input-number-handler-down', { 'ivu-input-number-handler-down-disabled': downDisabled }]"
          @click="down"
      >
        <span class="ivu-input-number-handler-down-inner" @click="preventDefault"><NIcon :size="10"><CaretDown/></NIcon></span>
      </a>
    </div>

    <div
        v-if="controls && controlsOutside"
        class="ivu-input-number-controls-outside-btn ivu-input-number-controls-outside-down"
        :class="{ 'ivu-input-number-controls-outside-btn-disabled': downDisabled }"
        @click="down"
    >
      <i><NIcon :size="12"><Minus/></NIcon></i>
    </div>
    <div
        v-if="controls && controlsOutside"
        class="ivu-input-number-controls-outside-btn ivu-input-number-controls-outside-up"
        :class="{ 'ivu-input-number-controls-outside-btn-disabled': upDisabled }"
        @click="up"
    >
      <i><NIcon :size="12"><Plus/></NIcon></i>
    </div>

    <div class="ivu-input-number-input-wrap">
      <input
          ref="inputRef"
          class="ivu-input-number-input"
          :class="{ 'mt-input-number-input-has-unit': !!unit }"
          type="text"
          inputmode="decimal"
          autocomplete="off"
          spellcheck="false"
          :id="elementId"
          :name="name"
          :autofocus="autofocus"
          :disabled="disabled"
          :readonly="readonly || !editable"
          :placeholder="placeholder"
          :value="displayValue"
          :title="integerError ? '请输入整数' : undefined"
          :aria-invalid="integerError ? 'true' : undefined"
          @input="onInput"
          @focus="onFocus"
          @blur="onBlur"
          @keydown="onKeyDown"
      />
      <span v-if="unit" class="mt-input-number-unit">{{ unit }}</span>
    </div>
  </div>
</template>

<script setup lang="ts">
/**
 * YlInputNumber —— 自研数字输入框（移植自 healthy-frame-web 的 MtInputNumber）
 *
 * 常规受控数字框把 `<input>` 的 value 直接绑成 `currentValue.toFixed(precision)`：
 * 每按一个键 → currentValue 变化 → DOM value 被整体重写 → 光标被浏览器打回末尾。
 * 所以配了 precision 之后输入 "1" 会立刻变成 "1.00"，想接着输 ".5" 必须重新点一次光标；
 * 同理它在输入过程中就按 min/max 夹取（min=10 时刚敲下 "5" 就被顶成 10），根本没法输入两位数。
 *
 * 本组件的做法：输入过程中 `<input>` 的显示值完全由用户键入的原始字符串决定（displayValue
 * 就是 DOM 里的那个字符串，Vue 不会去改它，光标自然不动），只做非法字符过滤；
 * precision 四舍五入、min/max 夹取、补零显示统统推迟到失焦 / 回车 / 点步进按钮时再做。
 *
 * 模板是纯原生元素（div / a / span / input），不依赖任何组件库的 InputNumber：换成
 * naive-ui 的 NInput 会重新引入"受控值回写光标"的问题，而本项目允许纯原生控件。
 * 步进按钮使用 @vicons/fa 的 CaretUp/CaretDown/Plus/Minus 组件，class 与点击逻辑保持不变；
 * 外观样式随组件自带（scoped），不再依赖外部控件库的样式表。
 */
import { ref, computed, watch, nextTick, type PropType } from "vue";
import { NIcon } from "naive-ui";
import { CaretUp, CaretDown, Minus, Plus } from "@vicons/fa";

const props = defineProps({
  /** Vue 3 v-model 的绑定值（父组件用 v-model 时走这里） */
  modelValue: { type: Number as PropType<number | null>, default: undefined },
  /** 老写法（:value + @input）的绑定值；与 modelValue 同时存在时以 modelValue 为准 */
  value: { type: Number as PropType<number | null>, default: null },
  max: { type: Number, default: Infinity },
  min: { type: Number, default: -Infinity },
  step: { type: Number, default: 1 },
  /** 小数位数；只在失焦/步进时生效，输入过程中不格式化 */
  precision: { type: Number as PropType<number | null>, default: null },
  size: { type: String as PropType<"small" | "large" | "default">, default: "default" },
  disabled: { type: Boolean, default: false },
  readonly: { type: Boolean, default: false },
  editable: { type: Boolean, default: true },
  autofocus: { type: Boolean, default: false },
  placeholder: { type: String, default: "" },
  name: { type: String, default: undefined },
  elementId: { type: String, default: undefined },
  /** 是否显示步进按钮 */
  controls: { type: Boolean, default: true },
  /** 步进按钮放到输入框两侧（同原 controls-outside） */
  controlsOutside: { type: Boolean, default: false },
  /** 失焦后对显示文本做二次加工，如加千分位；不影响 v-model 的数值 */
  formatter: { type: Function as PropType<(val: string) => string>, default: undefined },
  /** 解析用户输入，formatter 的逆运算 */
  parser: { type: Function as PropType<(val: string) => string>, default: undefined },
  /** 输入框内部末尾追加显示的单位文字，如 "%"/"元"；跟数字一起显示在框内，不占用 label 位置 */
  unit: { type: String, default: "" },
});

const emit = defineEmits<{
  (e: "input", val: number | null): void;
  (e: "update:modelValue", val: number | null): void;
  (e: "on-change", val: number | null): void;
  (e: "on-focus", ev: FocusEvent): void;
  (e: "on-blur", ev: FocusEvent): void;
  (e: "on-enter", val: number | null): void;
}>();

const inputRef = ref<HTMLInputElement | null>(null);
const focused = ref(false);
/** 输入框里显示的原始字符串，输入过程中就是用户敲进去的内容，不做任何重写 */
const displayValue = ref("");
/** 整数模式下敲了小数点的提示态（替代原先给表单容器注入校验状态的做法） */
const integerError = ref(false);

// ========================
// 数值工具
// ========================
const hasPrecision = computed(() => props.precision !== null && props.precision !== undefined && !isNaN(props.precision));

const normalize = (val: unknown): number | null => {
  if (val === null || val === undefined || val === "") return null;
  const num = Number(val);
  return isNaN(num) ? null : num;
};

/** 浮点安全加法，避免 0.1 + 0.2 = 0.30000000000000004 */
const addNum = (num1: number, num2: number) => {
  const decimals = (n: number) => {
    const parts = String(n).split(".");
    return parts.length > 1 ? parts[1].length : 0;
  };
  const m = Math.pow(10, Math.max(decimals(num1), decimals(num2)));
  return (Math.round(num1 * m) + Math.round(num2 * m)) / m;
};

const clamp = (val: number) => {
  if (val > props.max) return props.max;
  if (val < props.min) return props.min;
  return val;
};

const round = (val: number) => (hasPrecision.value ? Number(val.toFixed(props.precision as number)) : val);

/** 把数值转成失焦后展示的文本（补零 + formatter） */
const toDisplayText = (val: number | null) => {
  if (val === null) return "";
  const text = hasPrecision.value ? val.toFixed(props.precision as number) : String(val);
  return props.formatter ? String(props.formatter(text)) : text;
};

/** 把输入框里的字符串解析成数值 */
const parseDisplay = (text: string): number | null => {
  let raw = text.trim();
  if (props.parser) raw = String(props.parser(raw));
  if (raw === "" || raw === "-" || raw === "." || raw === "-.") return null;
  const num = Number(raw);
  return isNaN(num) ? null : num;
};

/**
 * 过滤非法字符：只留数字、一个小数点、开头的一个负号。
 * 故意不在这里限制小数位数——输入 "1.005" 的中途会经过 "1.00"，
 * 半路截断会让用户根本敲不进第三位，多余的位数留到失焦时四舍五入。
 * 例外：precision=0 的整数模式，小数点及其后面的内容直接截掉（敲不进去），
 * 从输入层面就只允许整数；同时在 onInput 里标红提示"请输入整数"（见 setIntegerError）。
 */
const sanitize = (raw: string) => {
  let text = raw.replace(/[^\d.-]/g, "");
  const negative = text.startsWith("-") && props.min < 0;
  text = text.replace(/-/g, "");
  if (props.precision === 0) {
    const dotIndex = text.indexOf(".");
    if (dotIndex !== -1) text = text.slice(0, dotIndex);
    return negative ? `-${text}` : text;
  }
  const firstDot = text.indexOf(".");
  if (firstDot !== -1) {
    text = text.slice(0, firstDot + 1) + text.slice(firstDot + 1).replace(/\./g, "");
  }
  return negative ? `-${text}` : text;
};

// ========================
// 与父组件的值同步
// ========================
/**
 * 当前外部值：Vue 3 的 v-model 走 modelValue，老写法走 value，两种都支持。
 * 用 v-model 时父组件只传 modelValue（没绑定时为 undefined，回落到 value）。
 */
const sourceValue = computed(() => normalize(props.modelValue !== undefined ? props.modelValue : props.value));

/** 上一次向外抛出的值，用来判断外部值的变化到底是不是自己引起的 */
let lastEmitted: number | null = sourceValue.value;

const emitValue = (val: number | null) => {
  if (val === lastEmitted) return;
  lastEmitted = val;
  emit("input", val);
  // Vue 3 的 v-model 监听的是 update:modelValue，同时抛出，父组件两种写法都能接到
  emit("update:modelValue", val);
  emit("on-change", val);
};

watch(
    sourceValue,
    (next) => {
      // 正在输入时，如果外部值就是当前输入框里的值（父组件把我们抛出去的值原样写回来），
      // 绝不能回写 displayValue，否则 "1" 又会变成 "1.00"，光标照样跳
      if (focused.value && parseDisplay(displayValue.value) === next) return;
      lastEmitted = next;
      displayValue.value = toDisplayText(next);
    },
    { immediate: true }
);

// precision / formatter 变了要重新排版一次（输入中不动，免得打断用户）
watch([() => props.precision, () => props.formatter], () => {
  if (focused.value) return;
  displayValue.value = toDisplayText(sourceValue.value);
});

// ========================
// 事件
// ========================
/**
 * 整数模式(precision=0)的字段级错误提示。
 * 原实现是在输入小数点时沿组件树向上找表单容器、直接改它的 validateState/validateMessage；
 * 本项目的表格不再把编辑控件注册进表单（校验统一走 useTableValidate 的数据侧校验），
 * 所以改成组件自己记住错误态：根节点挂 .ivu-input-number-integer-error 画红框，
 * input 上给 title/aria-invalid 说明，不再依赖任何表单容器。
 */
const setIntegerError = () => {
  integerError.value = true;
};

// 只清我们自己标上去的"请输入整数"提示，不影响数据侧校验的结论
const clearIntegerError = () => {
  integerError.value = false;
};

const onInput = (e: Event) => {
  const el = e.target as HTMLInputElement;
  const raw = el.value;
  // 整数模式下输入了小数点：拦掉，并标红提示"请输入整数"；输入恢复整数后清掉错误态
  if (props.precision === 0 && raw.includes(".")) {
    setIntegerError();
  } else {
    clearIntegerError();
  }
  const cleaned = sanitize(raw);
  if (cleaned !== raw) {
    // 有字符被过滤掉了，DOM 必须改写，此时手动把光标挪回等价位置
    const pos = Math.max(0, (el.selectionStart ?? raw.length) - (raw.length - cleaned.length));
    el.value = cleaned;
    el.setSelectionRange(pos, pos);
  }
  displayValue.value = cleaned;
  // 输入过程中只解析、不夹取不补零，让用户能完整敲完（min=10 时也能先经过 "1"）
  emitValue(parseDisplay(cleaned));
};

/** 失焦/回车时才做真正的规整：夹取 min/max + 按 precision 四舍五入 + 补零显示 */
const commit = () => {
  const parsed = parseDisplay(displayValue.value);
  const finalVal = parsed === null ? null : clamp(round(parsed));
  displayValue.value = toDisplayText(finalVal);
  emitValue(finalVal);
  return finalVal;
};

const onFocus = (e: FocusEvent) => {
  focused.value = true;
  emit("on-focus", e);
};

const onBlur = (e: FocusEvent) => {
  focused.value = false;
  commit();
  // 离开字段时值已经是合法整数，清掉"请输入整数"的临时错误态
  clearIntegerError();
  emit("on-blur", e);
};

const onKeyDown = (e: KeyboardEvent) => {
  if (e.key === "ArrowUp") {
    e.preventDefault();
    up();
  } else if (e.key === "ArrowDown") {
    e.preventDefault();
    down();
  } else if (e.key === "Enter") {
    emit("on-enter", commit());
  }
};

// ========================
// 步进
// ========================
const currentNumber = computed(() => parseDisplay(displayValue.value));

const upDisabled = computed(() => {
  const val = currentNumber.value;
  return props.disabled || props.readonly || (val !== null && val >= props.max);
});

const downDisabled = computed(() => {
  const val = currentNumber.value;
  return props.disabled || props.readonly || (val !== null && val <= props.min);
});

const changeStep = (type: "up" | "down") => {
  if (props.disabled || props.readonly) return;
  const base = currentNumber.value;
  // 空值时从 min 起步（min 为 -Infinity 则从 0 起步），保持原来的手感
  const start = base === null ? (isFinite(props.min) ? props.min : 0) : base;
  const next = clamp(round(addNum(start, type === "up" ? props.step : -props.step)));
  displayValue.value = toDisplayText(next);
  emitValue(next);
};

const up = () => {
  if (upDisabled.value) return;
  changeStep("up");
};

const down = () => {
  if (downDisabled.value) return;
  changeStep("down");
};

const preventDefault = (e: Event) => e.preventDefault();

// ========================
// 样式
// ========================
const wrapClasses = computed(() => [
  "ivu-input-number",
  {
    [`ivu-input-number-${props.size}`]: !!props.size,
    "ivu-input-number-disabled": props.disabled,
    "ivu-input-number-focused": focused.value,
    "ivu-input-number-controls-outside": props.controls && props.controlsOutside,
    "mt-input-number-no-controls": !props.controls,
    "ivu-input-number-integer-error": integerError.value,
  },
]);

const focus = () => {
  inputRef.value?.focus();
  nextTick(() => inputRef.value?.select());
};

const blur = () => inputRef.value?.blur();

defineExpose({ focus, blur });
</script>

<style scoped>
/* ============================================================
   1. 根容器
   下面这些外观样式原先由外部控件库的样式表提供；本项目不加载那套样式，
   因此改为组件自带（scoped）。class 名保持不变，调用方的选择器不受影响。
   ============================================================ */
.ivu-input-number {
  position: relative;
  display: inline-block;
  box-sizing: border-box;
  width: 80px;
  max-width: 100%;
  height: 32px;
  margin: 0;
  padding: 0;
  vertical-align: middle;
  font-size: 14px;
  line-height: 32px;
  color: var(--color-text-secondary);
  background-color: var(--color-surface);
  background-image: none;
  border: 1px solid var(--color-border);
  border-radius: 4px;
  overflow: hidden;
  cursor: default;
  transition: border-color 0.2s ease-in-out, box-shadow 0.2s ease-in-out;
}

.ivu-input-number:hover {
  border-color: var(--color-primary);
}

.ivu-input-number-focused,
.ivu-input-number-focused:hover {
  border-color: var(--color-primary);
  outline: 0;
  box-shadow: 0 0 0 2px color-mix(in srgb, var(--color-primary) 20%, transparent);
}

/* 整数模式(precision=0)下敲了小数点的红框提示，对应 script 里的 integerError */
.ivu-input-number-integer-error,
.ivu-input-number-integer-error:hover,
.ivu-input-number-integer-error.ivu-input-number-focused {
  border-color: var(--color-error);
  box-shadow: 0 0 0 2px color-mix(in srgb, var(--color-error) 20%, transparent);
}

.ivu-input-number-disabled,
.ivu-input-number-disabled:hover {
  color: var(--color-border-strong);
  background-color: var(--color-border);
  border-color: var(--color-border);
  cursor: not-allowed;
}

.ivu-input-number-large {
  height: 40px;
  font-size: 16px;
  line-height: 40px;
}

.ivu-input-number-small {
  height: 24px;
  border-radius: 3px;
}

/* ============================================================
   2. 输入区
   ============================================================ */
.ivu-input-number-input-wrap {
  position: relative;
  height: 100%;
  overflow: hidden;
}

.ivu-input-number-input {
  box-sizing: border-box;
  width: 100%;
  height: 100%;
  padding: 0 7px;
  font-size: inherit;
  line-height: inherit;
  color: var(--color-text-secondary);
  text-align: left;
  background-color: var(--color-surface);
  background-image: none;
  border: 0;
  border-radius: 4px;
  outline: 0;
  -moz-appearance: textfield;
  transition: all 0.2s linear;
}

.ivu-input-number-input::placeholder {
  color: var(--color-border-strong);
}

/* 显式白底 + inset 阴影压掉 autofill 染色，避免和其它输入框有色差 */
.ivu-input-number-input:-webkit-autofill {
  -webkit-text-fill-color: var(--color-text-secondary);
  box-shadow: 0 0 0 1000px var(--color-surface) inset !important;
  transition: background-color 9999s ease-in-out 0s;
}

/* 步进按钮是覆盖在输入框右侧的，数字要让出这一条，避免被按钮压住 */
.ivu-input-number:not(.mt-input-number-no-controls):not(.ivu-input-number-controls-outside) .ivu-input-number-input {
  padding-right: 25px;
}

/* 不显示步进按钮时，把给按钮预留的右侧内边距还给输入框 */
.mt-input-number-no-controls .ivu-input-number-input {
  padding-right: 7px;
}

.ivu-input-number-disabled .ivu-input-number-input {
  color: var(--color-border-strong);
  background-color: var(--color-border);
  cursor: not-allowed;
}

/* ============================================================
   3. 内嵌步进按钮
   ============================================================ */
.ivu-input-number-handler-wrap {
  position: absolute;
  top: 0;
  right: 0;
  width: 22px;
  height: 100%;
  background: var(--color-surface);
  border-left: 1px solid var(--color-border);
  border-radius: 0 4px 4px 0;
  opacity: 0;
  transition: opacity 0.2s ease-in-out;
}

.ivu-input-number:hover .ivu-input-number-handler-wrap {
  opacity: 1;
}

.ivu-input-number-disabled .ivu-input-number-handler-wrap {
  display: none;
}

.ivu-input-number-handler {
  position: relative;
  display: block;
  width: 100%;
  height: 50%;
  overflow: hidden;
  text-align: center;
  color: var(--color-text-tertiary);
  text-decoration: none;
  cursor: pointer;
}

.ivu-input-number-handler-down {
  border-top: 1px solid var(--color-border);
}

.ivu-input-number-handler-up-inner,
.ivu-input-number-handler-down-inner {
  position: absolute;
  inset: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  font-size: 10px;
  line-height: 1;
  color: var(--color-text-tertiary);
  user-select: none;
  transition: color 0.2s linear;
}

.ivu-input-number-handler:hover .ivu-input-number-handler-up-inner,
.ivu-input-number-handler:hover .ivu-input-number-handler-down-inner {
  color: var(--color-primary);
}

.ivu-input-number-handler-up-disabled,
.ivu-input-number-handler-down-disabled {
  cursor: not-allowed;
}

.ivu-input-number-handler-down-disabled .ivu-input-number-handler-up-inner,
.ivu-input-number-handler-down-disabled .ivu-input-number-handler-down-inner,
.ivu-input-number-handler-up-disabled .ivu-input-number-handler-up-inner,
.ivu-input-number-handler-up-disabled .ivu-input-number-handler-down-inner {
  color: var(--color-border-strong);
}

/* ============================================================
   4. 两侧步进按钮（controls-outside）
   ============================================================ */
.ivu-input-number-controls-outside {
  padding: 0 32px;
}

.ivu-input-number-controls-outside .ivu-input-number-input {
  padding-right: 7px;
  border-radius: 0;
}

.ivu-input-number-controls-outside-btn {
  position: absolute;
  top: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  width: 32px;
  height: 100%;
  color: var(--color-text-secondary);
  background-color: var(--color-surface-secondary);
  cursor: pointer;
}

.ivu-input-number-controls-outside-btn i {
  font-size: 16px;
  font-style: normal;
  line-height: 1;
}

.ivu-input-number-controls-outside-btn:hover i {
  color: var(--color-primary);
}

.ivu-input-number-controls-outside-down {
  left: 0;
  border-right: 1px solid var(--color-border);
}

.ivu-input-number-controls-outside-up {
  right: 0;
  border-left: 1px solid var(--color-border);
}

.ivu-input-number-controls-outside-btn-disabled,
.ivu-input-number-controls-outside-btn-disabled:hover {
  cursor: not-allowed;
}

.ivu-input-number-controls-outside-btn-disabled i,
.ivu-input-number-controls-outside-btn-disabled:hover i {
  color: var(--color-border-strong);
}

/* ============================================================
   5. 单位文字
   ============================================================ */
/* 单位文字：绝对定位贴在输入框内部右侧，不可选中/不可点击，纯展示 */
.mt-input-number-unit {
  position: absolute;
  top: 0;
  bottom: 0;
  right: 8px;
  display: flex;
  align-items: center;
  color: var(--color-text-tertiary);
  font-size: 12px;
  line-height: 1;
  pointer-events: none;
  user-select: none;
}

/* 有单位时输入框要让出右侧空间，数字不能跟单位文字重叠 */
.ivu-input-number-input.mt-input-number-input-has-unit {
  padding-right: 28px;
}

/* 同时显示步进按钮(22px 宽)时，单位要再往左让，避免被按钮盖住 */
.ivu-input-number:not(.mt-input-number-no-controls):not(.ivu-input-number-controls-outside) .ivu-input-number-input.mt-input-number-input-has-unit {
  padding-right: 48px;
}

.ivu-input-number:not(.mt-input-number-no-controls):not(.ivu-input-number-controls-outside) .mt-input-number-unit {
  right: 26px;
}
</style>
