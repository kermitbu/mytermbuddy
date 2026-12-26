/**
 * v-esc-close：弹窗挂载期间按 Esc 关闭。
 *
 * 用法：<div v-if="open" class="modal-mask" v-esc-close="() => (open = false)">
 * - 只在弹窗真正挂载时生效，v-if 卸载后自动移除监听，无需手动管理；
 * - 多个弹窗同时打开时仅最上层（最后挂载）响应，避免一次 Esc 连关多层；
 * - 在捕获阶段拦截，避免 Esc 继续传到终端/IME 层被当作按键发给 PTY；
 * - 输入法组字期间（isComposing）不拦截，交给 IME 自己处理；
 * - 带 data-esc-ignore 的控件（如快捷键录制框）内部按 Esc 时不触发关闭。
 */
import type { Directive } from "vue";

type EscHandler = () => void;

interface Entry {
  el: HTMLElement;
  handler: EscHandler;
}

/** 已挂载弹窗栈：数组尾部即最上层 */
const stack: Entry[] = [];

/** 全局唯一的按键监听，弹窗全部关闭后自动移除 */
const onKeydown = (e: KeyboardEvent) => {
  // 忽略按住 Esc 的自动重复，保证一次按键只关最上层弹窗
  if (e.key !== "Escape" || e.repeat || e.isComposing || e.defaultPrevented) return;
  const target = e.target as HTMLElement | null;
  if (target?.closest?.("[data-esc-ignore]")) return;
  const top = stack[stack.length - 1];
  if (!top) return;
  e.preventDefault();
  e.stopPropagation();
  top.handler();
};

export const vEscClose: Directive<HTMLElement, EscHandler> = {
  mounted(el, binding) {
    if (stack.length === 0) window.addEventListener("keydown", onKeydown, true);
    stack.push({ el, handler: binding.value });
  },
  updated(el, binding) {
    // 重渲染后传入的可能是新闭包，需同步，否则会关闭到旧状态
    const entry = stack.find((it) => it.el === el);
    if (entry) entry.handler = binding.value;
  },
  unmounted(el) {
    const index = stack.findIndex((it) => it.el === el);
    if (index >= 0) stack.splice(index, 1);
    if (stack.length === 0) window.removeEventListener("keydown", onKeydown, true);
  },
};
