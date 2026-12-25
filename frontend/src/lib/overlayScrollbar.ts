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

const THICKNESS = 10; // 竖向 thumb 视觉粗细（更宽、更易点按，贴近右边界）
const H_THICKNESS = 10; // 横向 thumb 也加宽
const MIN_THUMB = 24; // 最短 thumb，避免超长内容时滑块过小
const FADE_IN_MS = 300; // 淡入时长：快速响应，避免显得迟钝
const FADE_OUT_MS = 800; // 淡出时长更舒缓，避免滚动条「啪」地一下消失
const IDLE_HIDE_MS = 800; // 滚动停止后无悬停则延时淡出

const VERTICAL_OFFSET = 0; // 竖向 thumb 离右边界的距离（0 = 贴边）
const HORIZONTAL_OFFSET = 0; // 横向 thumb 离下边界的距离（0 = 贴边）

export type ScrollOrientation = "vertical" | "horizontal";

/** 自绘滚动条外观选项（不传则保持默认细条样式） */
export interface OverlayScrollbarOptions {
  /** thumb 厚度（竖向=宽、横向=高），缺省用 THICKNESS / H_THICKNESS；可传函数按容器实时计算 */
  thickness?: number | (() => number);
  /** thumb 背景，缺省 var(--border-strong)；可传半透明色做覆盖式指示 */
  background?: string;
  /** thumb 圆角，缺省为厚度一半（胶囊） */
  radius?: string;
}

/**
 * 为指定滚动容器挂载渐变滚动条。
 *
 * @param el          被监听的滚动容器
 * @param orientation 滚动方向
 * @param host        可选：自绘层的挂载容器。侧栏面板的滚动容器常因内外边距而
 *                    比侧栏边界内缩，thumb 若挂在容器上会「离分隔线较远」；
 *                    传入侧栏根节点后，thumb 改挂到根上并贴右边界绘制（仍按 el 的
 *                    可视区/滚动量计算长度与位置）。缺省时挂在 el 自身。
 * @param options     可选：自定义 thumb 厚度 / 背景 / 圆角（覆盖式滚动条用）
 * @returns 清理函数（元素卸载时必须调用，移除监听与自绘节点）
 */
export function attachOverlayScrollbar(
  el: HTMLElement,
  orientation: ScrollOrientation,
  host?: HTMLElement | null,
  options?: OverlayScrollbarOptions,
): () => void {
  // 幂等：按方向分别标记，使双轴溢出容器可同时挂竖向与横向两层
  const attachedKey = orientation === "vertical" ? "osbAttachedV" : "osbAttachedH";
  if (el.dataset[attachedKey] === "1") return () => {};
  el.dataset[attachedKey] = "1";

  const parent = host ?? el;
  const parentIsHost = parent !== el;
  const prevParentPosition = parent.style.position;
  if (getComputedStyle(parent).position === "static") parent.style.position = "relative";

  const vertical = orientation === "vertical";
  // 自定义厚度 / 背景 / 圆角：覆盖式滚动条用它做成与内容等高的半透明指示块
  const resolveThickness = () =>
    typeof options?.thickness === "function"
      ? options.thickness()
      : options?.thickness ?? (vertical ? THICKNESS : H_THICKNESS);
  const thickness = resolveThickness();
  const background = options?.background ?? "var(--border-strong)";
  const radius = options?.radius ?? `${thickness / 2}px`;
  const thumb = document.createElement("div");
  thumb.setAttribute("aria-hidden", "true");
  thumb.style.cssText = [
    "position:absolute",
    "pointer-events:none",
    `border-radius:${radius}`,
    `background:${background}`,
    `transition:opacity ${FADE_IN_MS}ms ease`,
    "opacity:0",
    "display:none",
    "z-index:3",
    vertical ? `width:${thickness}px` : `height:${thickness}px`,
  ].join(";");
  parent.appendChild(thumb);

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
    // 厚度按实时值更新（自定义厚度可能是随容器尺寸变化的函数）
    if (vertical) {
      thumb.style.width = `${resolveThickness()}px`;
      thumb.style.height = `${size}px`;
    } else {
      thumb.style.height = `${resolveThickness()}px`;
      thumb.style.width = `${size}px`;
    }
    if (parentIsHost) {
      // 挂在宿主机（侧栏根）上：把 el 可视区换算到宿主坐标，并贴右/下边界 1px
      const elRect = el.getBoundingClientRect();
      const hostRect = parent.getBoundingClientRect();
      if (vertical) {
        const top = Math.min(
          Math.max(elRect.top - hostRect.top + pos, 0),
          Math.max(0, parent.clientHeight - size),
        );
        thumb.style.top = `${top}px`;
        thumb.style.right = `${VERTICAL_OFFSET}px`;
      } else {
        const left = Math.min(
          Math.max(elRect.left - hostRect.left + pos, 0),
          Math.max(0, parent.clientWidth - size),
        );
        const top = Math.max(0, elRect.bottom - hostRect.top - resolveThickness() - HORIZONTAL_OFFSET);
        thumb.style.left = `${left}px`;
        thumb.style.top = `${top}px`;
        thumb.style.bottom = "";
      }
    } else if (vertical) {
      thumb.style.top = `${pos}px`;
      thumb.style.right = `${VERTICAL_OFFSET}px`;
    } else {
      thumb.style.left = `${pos}px`;
      thumb.style.bottom = `${HORIZONTAL_OFFSET}px`;
    }
  };

  const show = () => {
    // 出现快、消失慢：每次切换前重设过渡时长（inline transition 立即作用于本次变化）
    thumb.style.transition = `opacity ${FADE_IN_MS}ms ease`;
    thumb.style.opacity = "1";
  };
  const hide = () => {
    if (hovered) return;
    thumb.style.transition = `opacity ${FADE_OUT_MS}ms ease`;
    thumb.style.opacity = "0";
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
    update(); // 挂宿主时 el 可能因上方内容增删而位移，移入时先校正位置
    show();
  };
  const onLeave = () => {
    hovered = false;
    hide();
  };

  el.addEventListener("scroll", onScroll, { passive: true });
  el.addEventListener("pointerenter", onEnter, { passive: true });
  el.addEventListener("pointerleave", onLeave, { passive: true });
  // 宿主内部任意滚动（含外层容器滚动导致 el 位移）→ 校正 thumb 位置
  if (parentIsHost) parent.addEventListener("scroll", update, true);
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
    if (parentIsHost) parent.removeEventListener("scroll", update, true);
    sizeObserver.disconnect();
    contentObserver.disconnect();
    if (hideTimer) clearTimeout(hideTimer);
    thumb.remove();
    parent.style.position = prevParentPosition;
    delete el.dataset[attachedKey];
  };
}
