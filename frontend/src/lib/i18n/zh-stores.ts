/**
 * 中文文案分片：store 中会展示给用户的提示（会话 / 面板 / AI / 命令历史 / 快速命令 / 固定项 / SSH 密钥）
 * 由 i18n.ts 合并进主字典；中文是源语言，英文分片必须与之一一对应。
 */
export const zhStores: Record<string, string> = {
  // ===== sessionStore =====
  "sessionStore.localEnvGroup": "本地环境",
  // ===== sessionStore：会话标题与主机命名 =====
  "sessionStore.tabLabel.connection": "连接",
  "sessionStore.tabLabel.session": "会话",
  "sessionStore.defaultConnectionName": "连接",
  "sessionStore.duplicateSuffix": " - 副本",
  "sessionStore.duplicateSuffixN": " - 副本{i}",

  // ===== paneStore：终端 tab 标题 =====
  "paneStore.defaultTabName": "终端",
  "paneStore.broadcastTabTitle": "群发 ({count})",

  // ===== aiStore：AI 模式提示 =====
  "ai.needSession": "请先打开一个终端会话",
  "ai.sessionClosed": "会话已关闭，请重新打开终端后再试",

};
