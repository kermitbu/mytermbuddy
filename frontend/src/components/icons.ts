import type { PanelId } from "../stores/panelStore";

/**
 * 面板图标（类 VSCode Codicons 线描风格 SVG，避免使用 emoji）。
 * 每个图标为 24x24 viewBox 的描边路径，渲染时用 v-html 注入 <svg class="codicon">。
 * 颜色继承 currentColor（受父元素文字色控制），尺寸由使用处的 CSS 控制。
 */
const ICON_PATHS: Record<PanelId | "ai", string> = {
  // 连接管理：终端窗口
  sessions: '<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M7 9l3 3-3 3"/><path d="M13 15h4"/>',
  // 文件管理：文件夹
  "file-tree": '<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>',
  // 快速命令：闪电
  "quick-commands": '<path d="M13 2L4 14h7l-1 8 9-12h-7z"/>',
  // 搜索：放大镜（VSCode 风格，搜索主窗体终端文本）
  search: '<circle cx="11" cy="11" r="7"/><path d="M21 21l-4.3-4.3"/>',
  // 命令历史：时钟
  "command-history": '<circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 2"/>',
  // 设置：齿轮（类 VSCode/Material 的描边齿轮——带轮齿外圈 + 中心圆孔）
  settings: '<path d="M19.14 12.94c.04-.62.02-1.25-.06-1.88l2.05-1.58a.5.5 0 0 0 .12-.64l-1.94-3.36a.5.5 0 0 0-.6-.22l-2.42.93a7.4 7.4 0 0 0-1.62-.94l-.37-2.56a.5.5 0 0 0-.49-.42h-3.88a.5.5 0 0 0-.49.42l-.37 2.56a7.4 7.4 0 0 0-1.62.94l-2.42-.93a.5.5 0 0 0-.6.22L2.7 8.84a.5.5 0 0 0 .12.64l2.05 1.58a7.49 7.49 0 0 0 0 1.88l-2.05 1.58a.5.5 0 0 0-.12.64l1.94 3.36a.5.5 0 0 0 .6.22l2.42-.93c.5.38 1.04.7 1.62.94l.37 2.56a.5.5 0 0 0 .49.42h3.88a.5.5 0 0 0 .49-.42l.37-2.56a7.4 7.4 0 0 0 1.62-.94l2.42.93a.5.5 0 0 0 .6-.22l1.94-3.36a.5.5 0 0 0-.12-.64l-2.05-1.58zM12 15.5A3.5 3.5 0 1 1 12 8.5a3.5 3.5 0 0 1 0 7z"/>',
  // SSH 密钥：钥匙
  "ssh-keys": '<circle cx="8" cy="8" r="4"/><path d="M11 11l8 8M16 16l3-3M14 14l2-2"/>',
  // 资源监控：活动折线图
  "resource-monitor": '<path d="M3 12h4l3 8 4-16 3 8h4"/>',
  // 数据摆渡：双向箭头（跨主机中转）
  "data-ferry": '<path d="M3 8h15l-4-4M21 16H6l4 4"/>',
  // 文件穿梭：左右两栏 + 中间穿梭箭头
  "dir-compare": '<rect x="2" y="4" width="7" height="16" rx="1"/><rect x="15" y="4" width="7" height="16" rx="1"/><path d="M13 9h-3M13 9l-2-2M13 9l-2 2M11 15h3M11 15l2-2M11 15l2 2"/>',
  // 反馈与建议：对话气泡（内含感叹号，区分「反馈」与普通聊天）
  feedback: '<path d="M21 12a8 8 0 0 1-8 8H8l-4 3v-6.4A8 8 0 1 1 21 12z"/><path d="M12 8v5"/><path d="M12 15.6h.01"/>',
  // AI 模式：机器人头部（天线 + 眼睛 + 侧边接口）；「ai」不是 dock 面板，仅供 AI 覆盖层取图标
  ai: '<rect x="4" y="7" width="16" height="12" rx="3"/><path d="M12 3v4"/><circle cx="9" cy="13" r="1.2"/><circle cx="15" cy="13" r="1.2"/><path d="M9 17h6M2 12v3M22 12v3"/>',
};

export const getPanelIconSvg = (id: PanelId | "ai"): string =>
  `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" class="codicon" aria-hidden="true">${ICON_PATHS[id]}</svg>`;
