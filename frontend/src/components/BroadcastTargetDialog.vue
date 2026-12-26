<script setup lang="ts">
/**
 * BroadcastTargetDialog —— 群发目标选择弹窗（取代原「已连接主机」行内勾选）。
 *
 * 候选分两组：
 * - 已打开的会话：主区所有 terminal tab，复制其连接参数另建独立 bc_ 会话；
 * - 已管理的主机：按其连接参数建独立 bc_ 会话。
 * 所有目标均用 bc_ 前缀会话，不复用主区 tab 的 PTY，避免双画布争抢 resize。
 * 多选确认 → setBroadcastTargets（整体替换）并打开群发视图 tab。
 */
import { computed, ref } from "vue";
import { useSessionStore, type BroadcastTarget } from "../stores/sessionStore";
import { usePaneStore, type PaneNode, type TermTab } from "../stores/paneStore";
import { t } from "../lib/i18n";

const session = useSessionStore();
const pane = usePaneStore();

const emit = defineEmits<{ (e: "close"): void }>();

/** 候选①：主区已打开的终端 tab（遍历 pane 树所有 leaf 的非群发 tab）。
 *  注意：普通终端 tab 创建时未设 kind 字段（TermTab.kind 可选），故用「排除 broadcast 且有 sessionId」判定。
 *  携带 ssh/cwd 连接参数，供群发分块另建独立会话（不复用主区 tab 的 PTY）。 */
const openSessions = computed(() => {
  const out: {
    key: string;
    label: string;
    sessionId: string;
    hostId?: string;
    shell?: string;
    cwd?: string;
    ssh?: TermTab["ssh"];
  }[] = [];
  const walk = (node: PaneNode | null) => {
    if (!node) return;
    if (node.kind === "leaf") {
      for (const tab of node.tabs) {
        if (tab.kind !== "broadcast" && tab.sessionId) {
          out.push({
            key: tab.sessionId,
            label: tab.title,
            sessionId: tab.sessionId,
            hostId: tab.hostId,
            shell: tab.shell,
            cwd: tab.cwd,
            ssh: tab.ssh,
          });
        }
      }
    } else {
      walk(node.children[0]);
      walk(node.children[1]);
    }
  };
  walk(pane.root);
  return out;
});

/** 候选②：已管理主机（按其连接参数建独立 bc_<hostId> 会话；已开的可另选新会话） */
const managedHosts = computed(() =>
  session.allHosts.map((h) => ({
    key: `host:${h.id}`,
    label: h.name,
    hostId: h.id,
    shell: h.shell,
    ssh:
      h.hostType === "ssh" && h.address
        ? {
            host: h.address.trim(),
            port: h.port || 22,
            user: (h.user || "").trim(),
            password: h.password || "",
            group: h.group ?? "",
            displayName: h.name,
            keyId: h.keyId,
            credentialId: h.credentialId,
            keyData: h.keyData,
            keyPassphrase: h.keyPassphrase,
            x11Forwarding: h.x11Forwarding,
            x11Display: h.x11Display,
            x11Cookie: h.x11Cookie,
          }
        : undefined,
  })),
);

/** 当前仍存在的候选目标 key：过滤已关闭会话等失效引用 */
const validKeys = computed(
  () =>
    new Set([
      ...openSessions.value.map((o) => o.key),
      ...managedHosts.value.map((h) => h.key),
    ]),
);

/** 预填当前已选目标（仅保留仍有效的候选），便于二次编辑 */
const selected = ref<Set<string>>(
  new Set(session.broadcastTargets.map((target) => target.key).filter((k) => validKeys.value.has(k))),
);

const toggle = (key: string) => {
  const next = new Set(selected.value);
  if (next.has(key)) next.delete(key);
  else next.add(key);
  selected.value = next;
};

const selectedCount = computed(() => [...selected.value].filter((k) => validKeys.value.has(k)).length);

const confirm = () => {
  const targets: BroadcastTarget[] = [];
  for (const o of openSessions.value) {
    if (selected.value.has(o.key)) {
      targets.push({
        key: o.key,
        kind: "session",
        label: o.label,
        // 独立群发会话：bc_ + 原 sessionId（全局唯一），不与主区 tab 共用 PTY
        sessionId: `bc_${o.sessionId}`,
        hostId: o.hostId,
        shell: o.shell,
        cwd: o.cwd,
        ssh: o.ssh,
      });
    }
  }
  for (const h of managedHosts.value) {
    if (selected.value.has(h.key)) {
      targets.push({
        key: h.key,
        kind: "host",
        label: h.label,
        sessionId: `bc_${h.hostId}`,
        hostId: h.hostId,
        shell: h.shell,
        ssh: h.ssh,
      });
    }
  }
  session.setBroadcastTargets(targets);
  emit("close");
};

const cancel = () => emit("close");
</script>

<template>
  <Teleport to="body">
    <div class="modal-mask" @click.self="cancel" v-esc-close="cancel">
      <div class="modal bc-dialog">
        <div class="modal-title">{{ t("dialog.broadcastTarget.title") }}</div>
        <div class="modal-body">
          <p class="modal-desc">
            {{ t("dialog.broadcastTarget.desc") }}
          </p>

          <div class="bc-group">
            <div class="bc-group-title">{{ t("dialog.broadcastTarget.openSessions", { count: openSessions.length }) }}</div>
            <div v-if="openSessions.length" class="bc-list">
              <label v-for="o in openSessions" :key="o.key" class="bc-item" @click="toggle(o.key)">
                <span class="bc-check" :class="{ on: selected.has(o.key) }">
                  <svg v-if="selected.has(o.key)" viewBox="0 0 16 16" aria-hidden="true"><path d="M3 8.5l3.5 3.5L13 5" /></svg>
                </span>
                <span class="bc-tag session">{{ t("broadcast.tagSession") }}</span>
                <span class="bc-label">{{ o.label }}</span>
              </label>
            </div>
            <div v-else class="bc-empty">{{ t("dialog.broadcastTarget.noOpenSessions") }}</div>
          </div>

          <div class="bc-group">
            <div class="bc-group-title">{{ t("dialog.broadcastTarget.managedHosts", { count: managedHosts.length }) }}</div>
            <div v-if="managedHosts.length" class="bc-list">
              <label v-for="h in managedHosts" :key="h.key" class="bc-item" @click="toggle(h.key)">
                <span class="bc-check" :class="{ on: selected.has(h.key) }">
                  <svg v-if="selected.has(h.key)" viewBox="0 0 16 16" aria-hidden="true"><path d="M3 8.5l3.5 3.5L13 5" /></svg>
                </span>
                <span class="bc-tag host">{{ t("broadcast.tagHost") }}</span>
                <span class="bc-label">{{ h.label }}</span>
              </label>
            </div>
            <div v-else class="bc-empty">{{ t("dialog.broadcastTarget.noManagedHosts") }}</div>
          </div>
        </div>
        <div class="modal-actions">
          <span class="bc-count">{{ t("dialog.broadcastTarget.selected", { count: selectedCount }) }}</span>
          <button class="btn" @click="cancel">{{ t("dialog.broadcastTarget.cancel") }}</button>
          <button class="btn ok" :disabled="selectedCount === 0" @click="confirm">{{ t("dialog.broadcastTarget.confirm") }}</button>
        </div>
      </div>
    </div>
  </Teleport>
</template>

<style scoped src="./side-panel-shared.css"></style>
<style scoped>
.bc-dialog {
  width: 420px;
  max-width: 92vw;
}
.bc-group {
  margin-top: 10px;
}
.bc-group-title {
  font-size: calc(var(--ui-font-size) - 1px);
  color: var(--fg-muted);
  margin-bottom: 4px;
}
.bc-list {
  max-height: 220px;
  overflow-y: auto;
  border: 1px solid var(--border);
  border-radius: 4px;
}
.bc-item {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 6px 8px;
  cursor: default;
  font-size: calc(var(--ui-font-size) - 1px);
  color: var(--fg);
}
.bc-item:hover {
  background: var(--border);
}
.bc-check {
  width: 14px;
  height: 14px;
  border: 1px solid var(--fg-subtle);
  border-radius: 3px;
  flex-shrink: 0;
  display: flex;
  align-items: center;
  justify-content: center;
}
.bc-check.on {
  background: var(--accent);
  border-color: var(--accent);
}
.bc-check svg {
  width: 12px;
  height: 12px;
  fill: none;
  stroke: var(--bg-base);
  stroke-width: 2;
}
.bc-tag {
  font-size: calc(var(--ui-font-size) - 3px);
  padding: 0 5px;
  border-radius: 3px;
  line-height: 15px;
  flex-shrink: 0;
}
.bc-tag.session {
  color: var(--success);
  border: 1px solid var(--success);
}
.bc-tag.host {
  color: var(--accent);
  border: 1px solid var(--accent);
}
.bc-label {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.bc-empty {
  font-size: calc(var(--ui-font-size) - 1px);
  color: var(--fg-dim);
  padding: 6px 8px;
}
.bc-count {
  font-size: calc(var(--ui-font-size) - 1px);
  color: var(--fg-muted);
  margin-right: auto;
}
.bc-dialog .btn.ok:disabled {
  opacity: 0.5;
  cursor: default;
}
</style>
