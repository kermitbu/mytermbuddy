<script setup lang="ts">
/**
 * BroadcastTargetDialog —— 群发目标选择弹窗（取代原「已连接主机」行内勾选）。
 *
 * 候选分两组：
 * - 已打开的会话：主区所有 terminal tab，群发时复用其原 sessionId（网格内镜像同一 PTY）；
 * - 已管理的主机：群发时按 bc_<hostId> 新开专属群发会话。
 * 多选确认 → setBroadcastTargets（整体替换）并打开群发视图 tab。
 */
import { computed, ref } from "vue";
import { useSessionStore, type BroadcastTarget } from "../stores/sessionStore";
import { usePaneStore, type PaneNode } from "../stores/paneStore";

const session = useSessionStore();
const pane = usePaneStore();

const emit = defineEmits<{ (e: "close"): void }>();

/** 候选①：主区已打开的终端 tab（遍历 pane 树所有 leaf 的非群发 tab）。
 *  注意：普通终端 tab 创建时未设 kind 字段（TermTab.kind 可选），故用「排除 broadcast 且有 sessionId」判定。 */
const openSessions = computed(() => {
  const out: { key: string; label: string; sessionId: string; hostId?: string; shell?: string }[] = [];
  const walk = (node: PaneNode | null) => {
    if (!node) return;
    if (node.kind === "leaf") {
      for (const t of node.tabs) {
        if (t.kind !== "broadcast" && t.sessionId) {
          out.push({ key: t.sessionId, label: t.title, sessionId: t.sessionId, hostId: t.hostId, shell: t.shell });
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

/** 候选②：已管理主机（群发时新开 bc_<hostId> 会话；已开的可另选新会话） */
const managedHosts = computed(() =>
  session.allHosts.map((h) => ({
    key: `host:${h.id}`,
    label: h.name,
    hostId: h.id,
    shell: h.shell,
  })),
);

/** 预填当前已选目标，便于二次编辑 */
const selected = ref<Set<string>>(new Set(session.broadcastTargets.map((t) => t.key)));

const toggle = (key: string) => {
  const next = new Set(selected.value);
  if (next.has(key)) next.delete(key);
  else next.add(key);
  selected.value = next;
};

const selectedCount = computed(() => selected.value.size);

const confirm = () => {
  const targets: BroadcastTarget[] = [];
  for (const o of openSessions.value) {
    if (selected.value.has(o.key)) {
      targets.push({ key: o.key, kind: "session", label: o.label, sessionId: o.sessionId, hostId: o.hostId, shell: o.shell });
    }
  }
  for (const h of managedHosts.value) {
    if (selected.value.has(h.key)) {
      targets.push({ key: h.key, kind: "host", label: h.label, sessionId: `bc_${h.hostId}`, hostId: h.hostId, shell: h.shell });
    }
  }
  session.setBroadcastTargets(targets);
  emit("close");
};

const cancel = () => emit("close");
</script>

<template>
  <Teleport to="body">
    <div class="modal-mask" @click.self="cancel">
      <div class="modal bc-dialog">
        <div class="modal-title">选择群发目标</div>
        <div class="modal-body">
          <p class="modal-desc">
            勾选已打开的会话（复用其窗口，实时镜像输出）或已管理的主机（新开群发会话），确认后形成一个群发视图。
          </p>

          <div class="bc-group">
            <div class="bc-group-title">已打开的会话（{{ openSessions.length }}）</div>
            <div v-if="openSessions.length" class="bc-list">
              <label v-for="o in openSessions" :key="o.key" class="bc-item" @click="toggle(o.key)">
                <span class="bc-check" :class="{ on: selected.has(o.key) }">
                  <svg v-if="selected.has(o.key)" viewBox="0 0 16 16" aria-hidden="true"><path d="M3 8.5l3.5 3.5L13 5" /></svg>
                </span>
                <span class="bc-tag session">会话</span>
                <span class="bc-label">{{ o.label }}</span>
              </label>
            </div>
            <div v-else class="bc-empty">主区暂无已打开的终端</div>
          </div>

          <div class="bc-group">
            <div class="bc-group-title">已管理的主机（{{ managedHosts.length }}）</div>
            <div v-if="managedHosts.length" class="bc-list">
              <label v-for="h in managedHosts" :key="h.key" class="bc-item" @click="toggle(h.key)">
                <span class="bc-check" :class="{ on: selected.has(h.key) }">
                  <svg v-if="selected.has(h.key)" viewBox="0 0 16 16" aria-hidden="true"><path d="M3 8.5l3.5 3.5L13 5" /></svg>
                </span>
                <span class="bc-tag host">主机</span>
                <span class="bc-label">{{ h.label }}</span>
              </label>
            </div>
            <div v-else class="bc-empty">无已管理主机</div>
          </div>
        </div>
        <div class="modal-actions">
          <span class="bc-count">已选 {{ selectedCount }} 个</span>
          <button class="btn" @click="cancel">取消</button>
          <button class="btn ok" :disabled="selectedCount === 0" @click="confirm">确定</button>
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
