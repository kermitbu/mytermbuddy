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

  // ===== ferryStore: data ferry hints =====
  "ferryStore.connectFailed": "Failed to connect to {name}: {msg}",
  "ferryStore.needSource": "Select a source endpoint first",
  "ferryStore.needSourcePath": "Enter the source path",
  "ferryStore.needTarget": "Select at least one target endpoint",
  "ferryStore.needTargetPath": "Enter a target path for every target",
  "ferryStore.startFailed": "Failed to start the transfer: {msg}",
  "ferryStore.cancelFailed": "Failed to cancel: {msg}",
  "ferryStore.resolveFailed": "Failed to submit the decision: {msg}",
  "ferryStore.listDirFailed": "Failed to read the directory: {msg}",
  "ferryStore.cancelled": "Transfer cancelled",
  "ferryStore.finishedWithFailures": "Transfer finished: {count} target(s) failed",
  "ferryStore.done": "Transfer complete",
  "ferryStore.failed": "Transfer failed: {msg}",

  // ===== quickCommandStore: initial seed data =====
  "quickCmdStore.seedGroupSys": "System status",
  "quickCmdStore.seedGroupNet": "Network",
  "quickCmdStore.seedUptime": "Uptime",
  "quickCmdStore.seedDisk": "Disk usage",
  "quickCmdStore.seedMemory": "Memory",
  "quickCmdStore.seedPorts": "Listening ports",
  "quickCmdStore.seedProcesses": "Live processes",
};
