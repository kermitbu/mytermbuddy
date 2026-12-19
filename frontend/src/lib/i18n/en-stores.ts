/**
 * 英文文案分片：store 中会展示给用户的提示
 * 键必须与 zh-stores.ts 完全一致。
 */
export const enStores: Record<string, string> = {
  // ===== sessionStore: session labels and host naming =====
  "sessionStore.localEnvGroup": "Local environment",
  "sessionStore.tabLabel.connection": "Connection",
  "sessionStore.tabLabel.session": "Session",
  "sessionStore.defaultConnectionName": "Connection",
  "sessionStore.duplicateSuffix": " - Copy",
  "sessionStore.duplicateSuffixN": " - Copy {i}",

  // ===== paneStore: terminal tab titles =====
  "paneStore.defaultTabName": "Terminal",
  "paneStore.broadcastTabTitle": "Broadcast ({count})",

  // ===== aiStore: AI mode hints =====
  "ai.needSession": "Open a terminal session first",
  "ai.sessionClosed": "This session is closed — reopen a terminal and try again",

};
