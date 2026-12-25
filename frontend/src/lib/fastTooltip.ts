/**
 * fastTooltip.ts —— 全局快速悬停提示
 *
 * 原生 title 属性的弹出延迟由操作系统/浏览器决定（WebView2 约 0.5–1s），
 * 无法通过 CSS/JS 调整。这里用事件委托接管所有带 title 的元素：
 * - pointerover 时读取 title 文本，并临时移除该属性以阻止系统原生提示；
 * - 短延迟（SHOW_DELAY）后在元素上方/下方绘制自绘气泡；
 * - pointerout / 点击 / 滚动 / 失焦时收起并还原 title。
 *
 * 只接管 DOM，不侵入各组件模板：现有 title 无需改写即可获得更快的提示。
 */

/** 悬停到弹出的延迟（ms）：明显快于原生 title，又不至于扫过时误弹 */
const SHOW_DELAY = 120;

let tip: HTMLDivElement | null = null;
let timer = 0;
/** 当前悬停且带 title 的元素 */
let current: HTMLElement | null = null;
/** 被临时移除的 title 原文，移出时还原 */
let savedTitle = "";

/** 懒创建单例气泡元素与样式（沿用主题 CSS 变量，自动适配配色） */
function ensureTip(): HTMLDivElement {
  if (tip) return tip;
  const el = document.createElement("div");
  el.className = "fast-tip";
  el.setAttribute("aria-hidden", "true");
  document.body.appendChild(el);

  const style = document.createElement("style");
  style.textContent = `
.fast-tip{position:fixed;left:0;top:0;z-index:99999;pointer-events:none;
  max-width:320px;padding:4px 8px;border-radius:6px;
  background:var(--bg-panel,#252526);color:var(--fg,#ddd);
  border:1px solid var(--border,#3c3c3c);
  font-size:calc(var(--ui-font-size,13px) - 2px);line-height:1.5;
  white-space:pre-wrap;word-break:break-word;
  box-shadow:0 4px 14px rgba(0,0,0,.35);
  opacity:0;transform:translateY(2px);
  transition:opacity .08s ease,transform .08s ease;}
.fast-tip.on{opacity:1;transform:translateY(0);}
`;
  document.head.appendChild(style);
  tip = el;
  return el;
}

/** 按目标元素位置摆放气泡：优先上方，空间不足翻到下方，并夹在视口内 */
function place(el: HTMLElement) {
  const t = ensureTip();
  const r = el.getBoundingClientRect();
  // 先复位再测量，避免上一次的位置与尺寸影响本次宽度计算
  t.style.left = "0px";
  t.style.top = "0px";
  const tw = t.offsetWidth;
  const th = t.offsetHeight;
  let x = r.left + r.width / 2 - tw / 2;
  let y = r.top - th - 6;
  if (y < 4) y = r.bottom + 6;
  x = Math.max(4, Math.min(x, window.innerWidth - tw - 4));
  y = Math.max(4, Math.min(y, window.innerHeight - th - 4));
  t.style.left = `${x}px`;
  t.style.top = `${y}px`;
}

/** 收起气泡并还原被临时移除的 title */
function hide() {
  window.clearTimeout(timer);
  timer = 0;
  if (tip) tip.classList.remove("on");
  if (current) {
    // 悬停期间组件若已重新写入 title，则不用旧值覆盖
    if (current.isConnected && !current.hasAttribute("title") && savedTitle) {
      current.setAttribute("title", savedTitle);
    }
    current = null;
    savedTitle = "";
  }
}

/** 立即收起（供外部交互事件复用） */
export function hideFastTooltip() {
  hide();
}

let installed = false;

/** 安装全局委托监听；重复调用无副作用 */
export function installFastTooltip() {
  if (installed) return;
  installed = true;

  // 捕获阶段处理，避免被组件的 stopPropagation 拦截
  document.addEventListener(
    "pointerover",
    (e) => {
      const target = (e.target as HTMLElement | null)?.closest("[title]") as HTMLElement | null;
      if (!target) return;
      const text = target.getAttribute("title") ?? "";
      if (!text || current === target) return;
      hide(); // 先收起上一个并还原其 title
      current = target;
      savedTitle = text;
      target.removeAttribute("title"); // 同步移除，阻止系统原生提示
      timer = window.setTimeout(() => {
        // 目标在延迟期间被移除（不触发 pointerout）：不显示左上角气泡
        if (!target.isConnected) {
          hide();
          return;
        }
        const t = ensureTip();
        t.textContent = text;
        t.classList.add("on");
        place(target);
      }, SHOW_DELAY);
    },
    true,
  );

  document.addEventListener(
    "pointerout",
    (e) => {
      if (!current) return;
      // 在同一元素的子节点间移动不算离开
      const related = e.relatedTarget as Node | null;
      if (related && current.contains(related)) return;
      hide();
    },
    true,
  );

  // 触发交互时立即收起，避免气泡滞留在已变化的界面上
  document.addEventListener("pointerdown", hide, true);
  window.addEventListener("scroll", hide, true);
  window.addEventListener("blur", hide);
  // 元素被移除不会触发 pointerout：监听 DOM 移除及时收起气泡并还原 title
  new MutationObserver(() => {
    if (current && !current.isConnected) hide();
  }).observe(document.body, { childList: true, subtree: true });
}
