# .agent 目录说明

本目录存放 MyTerm 的 AI 辅助资产，随 git 提交；各 IDE 的专属目录通过链接指向这里，避免多份副本失同步。

## 目录结构

| 路径 | 内容 | 维护方式 |
| --- | --- | --- |
| `skills/myterm-coding-standard/` | 编码规范技能：`SKILL.md` 入口（红线摘要）+ `references/rust-standard.md`、`references/frontend-standard.md` 全文 | 规范唯一源头，改规范只改这里 |
| `skills/release-workflow/` | 发版技能：`SKILL.md` 十步流程 + `scripts/`（`bump_version.py`、`collect_changes.py`）+ `references/project-config.md` + `assets/RELEASE.template.md` | 发版流程变动时同步 |
| `knowledge/` | 项目知识库，见 `knowledge/README.md` | 代码结构或行为变化导致知识过时时同步更新 |

AI 入口在仓库根目录 `AGENTS.md`。

## IDE 技能链接

`.claude/` 与 `.trae/` 在 `.gitignore` 中忽略，克隆仓库后需在本地创建链接，指向 `.agent/skills/` 下的技能目录。Windows 使用目录 junction：

```powershell
New-Item -ItemType Directory -Force .claude\skills | Out-Null
New-Item -ItemType Junction -Path .claude\skills\myterm-coding-standard -Target .agent\skills\myterm-coding-standard
New-Item -ItemType Junction -Path .claude\skills\release-workflow -Target .agent\skills\release-workflow

New-Item -ItemType Directory -Force .trae\skills | Out-Null
New-Item -ItemType Junction -Path .trae\skills\myterm-coding-standard -Target .agent\skills\myterm-coding-standard
New-Item -ItemType Junction -Path .trae\skills\release-workflow -Target .agent\skills\release-workflow
```

Linux / macOS 使用符号链接：

```bash
mkdir -p .claude/skills .trae/skills
ln -s ../../.agent/skills/myterm-coding-standard .claude/skills/myterm-coding-standard
ln -s ../../.agent/skills/release-workflow .claude/skills/release-workflow
ln -s ../../.agent/skills/myterm-coding-standard .trae/skills/myterm-coding-standard
ln -s ../../.agent/skills/release-workflow .trae/skills/release-workflow
```

`.codebuddy/` 为历史目录，按既有约定保留，不删除。
