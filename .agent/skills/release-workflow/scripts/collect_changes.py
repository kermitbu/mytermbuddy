#!/usr/bin/env python3
"""收集自上一个 tag 以来的提交，输出结构化变更履历素材。

用法：
    python collect_changes.py [--repo <path>] [--since <ref>]

默认自动查找最近的 tag 作为起点；仓库无 tag 时从根提交开始。
输出 JSON，调用方据此撰写发布说明中的「本次更新」章节。
"""

import argparse
import json
import re
import subprocess
import sys
from pathlib import Path

# Windows 控制台默认 GBK，强制以 UTF-8 输出 JSON，避免中文乱码
if hasattr(sys.stdout, "reconfigure"):
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")

# Conventional Commits 类型到中文分类的映射
CONVENTIONAL_TYPES = {
    "feat": "新增",
    "fix": "修复",
    "perf": "优化",
    "refactor": "重构",
    "docs": "文档",
    "test": "测试",
    "build": "构建",
    "ci": "持续集成",
    "chore": "杂项",
    "style": "样式",
    "revert": "回退",
}

SUBJECT_RE = re.compile(r"^(\w+)(?:\([^)]*\))?(!)?:\s*(.*)$")


def git(repo, args):
    """执行 git 命令，返回 (returncode, stdout, stderr)。"""
    result = subprocess.run(
        ["git", "-C", str(repo)] + args,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    return result.returncode, result.stdout.strip(), result.stderr.strip()


def main():
    parser = argparse.ArgumentParser(description="收集发版变更履历素材")
    parser.add_argument("--repo", default=".", help="仓库路径，默认当前目录")
    parser.add_argument("--since", help="起始 ref，默认自动查找最近的 tag")
    args = parser.parse_args()

    repo = Path(args.repo).resolve()
    code, output, error = git(repo, ["rev-parse", "--is-inside-work-tree"])
    if code != 0 or output != "true":
        print(json.dumps({"ok": False, "error": f"不是有效 git 仓库: {error}"}, ensure_ascii=False))
        sys.exit(2)

    since = args.since
    since_commit = None
    if not since:
        code, output, _ = git(repo, ["describe", "--tags", "--abbrev=0"])
        if code == 0 and output:
            since = output
            _, since_commit, _ = git(repo, ["rev-parse", "--short", since])
        else:
            _, since_commit, _ = git(repo, ["rev-list", "--max-parents=0", "HEAD"])
            if since_commit:
                since_commit = since_commit.splitlines()[0][:8]

    rev_range = f"{since}..HEAD" if since else "HEAD"
    _, head_commit, _ = git(repo, ["rev-parse", "--short", "HEAD"])

    # 用不可见控制字符分隔字段与记录，避免与提交内容冲突
    fmt = "%H%x1f%h%x1f%s%x1f%b%x1e"
    code, output, error = git(repo, ["log", rev_range, f"--pretty=format:{fmt}"])
    if code != 0:
        print(json.dumps({"ok": False, "error": f"git log 失败: {error}"}, ensure_ascii=False))
        sys.exit(2)

    groups = {label: [] for label in CONVENTIONAL_TYPES.values()}
    groups["其他"] = []
    commits = []

    for record in output.split("\x1e"):
        record = record.strip("\n")
        if not record:
            continue
        parts = record.split("\x1f")
        if len(parts) < 3:
            continue
        full_hash, short_hash, subject = parts[0], parts[1], parts[2]
        body = parts[3].strip() if len(parts) > 3 else ""

        matched = SUBJECT_RE.match(subject)
        if matched and matched.group(1).lower() in CONVENTIONAL_TYPES:
            commit_type = matched.group(1).lower()
            label = CONVENTIONAL_TYPES[commit_type]
            clean_subject = matched.group(3)
            breaking = bool(matched.group(2))
        else:
            label = "其他"
            clean_subject = subject
            breaking = subject.startswith("BREAKING CHANGE")

        entry = {
            "hash": short_hash,
            "full_hash": full_hash,
            "subject": clean_subject,
            "body": body,
            "breaking": breaking,
        }
        commits.append(entry)
        groups[label].append({"hash": short_hash, "subject": clean_subject, "body": body})

    summary = {
        "ok": True,
        "repo": str(repo),
        "since": since or "(root)",
        "since_commit": since_commit,
        "head_commit": head_commit,
        "commit_count": len(commits),
        "groups": {label: items for label, items in groups.items() if items},
        "commits": commits,
    }
    print(json.dumps(summary, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
