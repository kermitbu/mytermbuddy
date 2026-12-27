# .agents 目录说明

本目录存放 MyTermBuddy 的 AI 辅助资产，随 git 提交；各 IDE 的专属目录通过链接指向这里，避免多份副本失同步。

## 目录结构

| 路径 | 内容 | 维护方式 |
| --- | --- | --- |
| `skills/feature-delivery/` | 需求到交付技能：碰撞需求 → 需求卡与验收标准 → 一次确认 → 设计（含 knowledge 影响清单）→ 编码测试 → 收口核对 | 流程或确认节奏变动时同步 |
| `skills/mytermbuddy-coding-standard/` | 编码规范技能：`SKILL.md` 入口（红线摘要）+ `references/rust-standard.md`、`references/frontend-standard.md` 全文 | 规范唯一源头，改规范只改这里 |
| `skills/release-workflow/` | 发版技能：`SKILL.md` 十步流程 + `scripts/`（`bump_version.py`、`collect_changes.py`）+ `references/project-config.md` + `assets/RELEASE.template.md` | 发版流程变动时同步 |
| `knowledge/` | 项目知识库，见 `knowledge/README.md` | 代码结构或行为变化导致知识过时时同步更新 |

AI 入口在仓库根目录 `AGENTS.md`。

## IDE 技能链接

`.agents/skills/` 是 Agent Skills 的跨工具标准位置：ZCode、Codex 等原生扫描该目录，无需任何链接；`.claude/`、`.trae/`、`.cursor/` 只认各自专属目录，在 `.gitignore` 中忽略，克隆仓库后需在本地创建 junction / 符号链接指向 `.agents/skills/`。Windows 使用目录 junction：

```powershell
New-Item -ItemType Directory -Force .claude\skills | Out-Null
New-Item -ItemType Junction -Path .claude\skills\feature-delivery -Target .agents\skills\feature-delivery
New-Item -ItemType Junction -Path .claude\skills\mytermbuddy-coding-standard -Target .agents\skills\mytermbuddy-coding-standard
New-Item -ItemType Junction -Path .claude\skills\release-workflow -Target .agents\skills\release-workflow

New-Item -ItemType Directory -Force .trae\skills | Out-Null
New-Item -ItemType Junction -Path .trae\skills\feature-delivery -Target .agents\skills\feature-delivery
New-Item -ItemType Junction -Path .trae\skills\mytermbuddy-coding-standard -Target .agents\skills\mytermbuddy-coding-standard
New-Item -ItemType Junction -Path .trae\skills\release-workflow -Target .agents\skills\release-workflow

New-Item -ItemType Directory -Force .cursor\skills | Out-Null
New-Item -ItemType Junction -Path .cursor\skills\feature-delivery -Target .agents\skills\feature-delivery
New-Item -ItemType Junction -Path .cursor\skills\mytermbuddy-coding-standard -Target .agents\skills\mytermbuddy-coding-standard
New-Item -ItemType Junction -Path .cursor\skills\release-workflow -Target .agents\skills\release-workflow
```

Linux / macOS 使用符号链接：

```bash
mkdir -p .claude/skills .trae/skills .cursor/skills
for skill in feature-delivery mytermbuddy-coding-standard release-workflow; do
  ln -s ../../.agents/skills/$skill .claude/skills/$skill
  ln -s ../../.agents/skills/$skill .trae/skills/$skill
  ln -s ../../.agents/skills/$skill .cursor/skills/$skill
done
```
