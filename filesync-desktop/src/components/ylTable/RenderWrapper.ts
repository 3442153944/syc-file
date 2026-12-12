import { h } from 'vue';

/**
 * Vue 2.7 兼容的 render 函数包装组件：column.render / renderHeader / rowRender 等
 * 高阶 render 属性都通过它转成真正的组件渲染。editTable.vue 与 YlSubTable.vue 共用，
 * 避免两处各自维护一份完全相同的定义。
 */
export const RenderWrapper = {
  props: ['renderFn', 'row', 'column', 'index'],
  setup(props: any) {
    return () => props.renderFn(
      { row: props.row, column: props.column, index: props.index },
      h,
    );
  },
};
