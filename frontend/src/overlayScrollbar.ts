/**
 * 覆盖式渐变滚动条（VSCode 风格）
 *
 * 为什么自绘：WebView2 的 `::-webkit-scrollbar-thumb` 不支持 transition，
 * 悬停显示/隐藏只能瞬间切换，观感生硬。因此在原生滚动条所在的窄条区域
 * 叠加一层自绘 thumb，用 opacity 过渡实现真正的淡入淡出。
 *
 * 约定：原生滚动条保持透明（仍占位、仍可拖拽）；本层 pointer-events: none，
 * 不拦截容器内任何鼠标操作；容器若不是定位上下文会自动临时设为 relative。
 */

const THICKNESS = 6; // thumb 视觉粗细（原生条宽 8px，右侧留 1px 边）
const MIN_THUMB = 24; // 最短 thumb，避免超长内容时滑块过小
const FADE_MS = 350; // 淡入淡出时长，贴近 VSCode 的柔和过渡
const IDLE_HIDE_MS = 700; // 滚动停止后无悬停则延时淡出

export type ScrollOrientation = "vertical" | "horizontal";

/**
 * 为指定滚动容器挂载渐变滚动条。
 * @returns 清理函数（元素卸载时必须调用，移除监听与自绘节点）
 */
export function attachOverlayScrollbar(
  el: HTMLElement,
  orientation: ScrollOrientation,
): () => void {
  // 幂等：同一容器只挂一层（重复扫描时不再叠加）
  if (el.dataset.osbAttached === "1") return () => {};
  el.dataset.osbAttached = "1";

  const prevPosition = el.style.position;
  if (getComputedStyle(el).position === "static") el.style.position = "relative";

  const vertical = orientation === "vertical";
  const thumb = document.createElement("div");
  thumb.setAttribute("aria-hidden", "true");
  thumb.style.cssText = [
    "position:absolute",
    "pointer-events:none",
    `border-radius:${THICKNESS / 2}px`,
    "background:var(--border-strong)",
    `transition:opacity ${FADE_MS}ms ease`,
    "opacity:0",
    "z-index:3",
    vertical ? `width:${THICKNESS}px;right:1px` : `height:${THICKNESS}px;bottom:1px`,
  ].join(";");
  el.appendChild(thumb);

  let hovered = false;
  let hideTimer: ReturnType<typeof setTimeout> | null = null;

  /** 按「可视区 / 内容长度 / 当前滚动量」重算滑块长度与位置 */
  const update = () => {
    const view = vertical ? el.clientHeight : el.clientWidth;
    const total = vertical ? el.scrollHeight : el.scrollWidth;
    // 内容不足一屏（留 1px 容差）：没有可滚动空间，直接隐藏
    if (total <= view + 1) {
      thumb.style.display = "none";
      return;
    }
    thumb.style.display = "block";
    const size = Math.max(MIN_THUMB, (view / total) * view);
    const maxPos = view - size;
    const maxScroll = total - view;
    const scroll = vertical ? el.scrollTop : el.scrollLeft;
    const pos = maxScroll > 0 ? (scroll / maxScroll) * maxPos : 0;
    if (vertical) {
      thumb.style.height = `${size}px`;
      thumb.style.top = `${pos}px`;
    } else {
      thumb.style.width = `${size}px`;
      thumb.style.left = `${pos}px`;
    }
  };

  const show = () => {
    thumb.style.opacity = "1";
  };
  const hide = () => {
    if (!hovered) thumb.style.opacity = "0";
  };

  /** 滚动过程中保持可见，停止滚动一段时间且无悬停再淡出 */
  const onScroll = () => {
    update();
    show();
    if (hideTimer) clearTimeout(hideTimer);
    hideTimer = setTimeout(hide, IDLE_HIDE_MS);
  };
  const onEnter = () => {
    hovered = true;
    show();
  };
  const onLeave = () => {
    hovered = false;
    hide();
  };

  el.addEventListener("scroll", onScroll, { passive: true });
  el.addEventListener("pointerenter", onEnter, { passive: true });
  el.addEventListener("pointerleave", onLeave, { passive: true });
  // 容器尺寸变化（窗口缩放、侧栏拖宽）→ 重算
  const sizeObserver = new ResizeObserver(update);
  sizeObserver.observe(el);
  // 内容增删（新会话、分组展开）→ scrollHeight 变化，重算滑块
  const contentObserver = new MutationObserver(update);
  contentObserver.observe(el, { childList: true, subtree: true, characterData: true });

  update();

  return () => {
    el.removeEventListener("scroll", onScroll);
    el.removeEventListener("pointerenter", onEnter);
    el.removeEventListener("pointerleave", onLeave);
    sizeObserver.disconnect();
    contentObserver.disconnect();
    if (hideTimer) clearTimeout(hideTimer);
    thumb.remove();
    el.style.position = prevPosition;
    delete el.dataset.osbAttached;
  };
}
