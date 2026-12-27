#!/usr/bin/env python3
"""同步版本号到项目中的多个文件。

用法：
    python bump_version.py <new_version> [--root <repo_root>] [--config <json>] [--dry-run]

默认使用内置的 mytermbuddy 项目预设。其他项目通过 --config 传入 JSON 配置文件。
输出 JSON 摘要，便于调用方解析。配置文件格式见 references/project-config.md。
"""

import argparse
import json
import re
import sys
from pathlib import Path

# MyTermBuddy 项目预设：版本号散落在 8 个文件中，必须同步修改
MYTERMBUDDY_CONFIG = {
    "project": "mytermbuddy",
    "version_files": [
        {
            "path": "Cargo.toml",
            "pattern": r'(?m)^version = "[^"]+"',
            "template": 'version = "{version}"',
        },
        {
            "path": "package.json",
            "pattern": r'"version":\s*"[^"]+"',
            "template": '"version": "{version}"',
        },
        {
            "path": "tauri.conf.json",
            "pattern": r'"version":\s*"[^"]+"',
            "template": '"version": "{version}"',
        },
        {
            "path": "frontend/package.json",
            "pattern": r'"version":\s*"[^"]+"',
            "template": '"version": "{version}"',
        },
        {
            # npm 的 lock 只改根版本元数据：前两处依次是顶层 version 与 packages[""].version，
            # 都位于依赖清单之前，用 count=2 限定范围，避免误改同名依赖版本
            "path": "package-lock.json",
            "pattern": r'"version":\s*"[^"]+"',
            "template": '"version": "{version}"',
            "count": 2,
        },
        {
            "path": "frontend/package-lock.json",
            "pattern": r'"version":\s*"[^"]+"',
            "template": '"version": "{version}"',
            "count": 2,
        },
        {
            "path": "README.md",
            "pattern": r'\|\s*当前版本\s*\|\s*[^|]+\s*\|',
            "template": "| 当前版本 | {version} |",
        },
        {
            "path": "Cargo.lock",
            "pattern": r'(?s)(name = "mytermbuddy"\r?\nversion = ")[^"]+(")',
            "template": r"\g<1>{version}\g<2>",
        },
    ],
}

# 语义化版本：允许 0.8.0、1.2.3-beta.1、2.0.0+build.5
VERSION_RE = re.compile(r"^\d+\.\d+\.\d+(?:[-+][0-9A-Za-z.-]+)?$")


def load_config(config_path):
    """加载配置：未指定时使用内置 mytermbuddy 预设。"""
    if not config_path:
        return MYTERMBUDDY_CONFIG
    return json.loads(Path(config_path).read_text(encoding="utf-8"))


def read_current_version(root, config):
    """从第一个版本文件读取当前版本号，便于调用方判断递增关系。"""
    first = config["version_files"][0]
    path = root / first["path"]
    if not path.exists():
        return None
    text = path.read_text(encoding="utf-8")
    matched = re.search(first["pattern"], text)
    if not matched:
        return None
    version_match = re.search(r"\d+\.\d+\.\d+(?:[-+][0-9A-Za-z.-]+)?", matched.group(0))
    return version_match.group(0) if version_match else None


def read_text_keep_newline(path):
    """按原样读取文本，保留 CRLF / LF。"""
    with open(path, "r", encoding="utf-8", newline="") as handle:
        return handle.read()


def write_text_keep_newline(path, text):
    """按原样写入文本，保留 CRLF / LF。"""
    with open(path, "w", encoding="utf-8", newline="") as handle:
        handle.write(text)


def main():
    parser = argparse.ArgumentParser(description="同步版本号到项目文件")
    parser.add_argument("version", help="目标版本号，如 0.8.0 或 v0.8.0")
    parser.add_argument("--root", default=".", help="仓库根目录，默认当前目录")
    parser.add_argument("--config", help="自定义 JSON 配置文件")
    parser.add_argument("--dry-run", action="store_true", help="仅预览，不写文件")
    args = parser.parse_args()

    version = args.version.strip()
    if version[:1] in ("v", "V"):
        version = version[1:]
    if not VERSION_RE.match(version):
        print(json.dumps({"ok": False, "error": f"版本号不合法: {args.version}"}, ensure_ascii=False))
        sys.exit(2)

    config = load_config(args.config)
    root = Path(args.root).resolve()
    current = read_current_version(root, config)

    results = []
    has_failure = False
    for item in config["version_files"]:
        relative_path = item["path"]
        path = root / relative_path
        if not path.exists():
            results.append({"file": relative_path, "status": "missing", "replacements": 0})
            has_failure = True
            continue

        text = read_text_keep_newline(path)
        replacement = item["template"].replace("{version}", version)
        # count 限制替换次数（0 表示不限），lock 文件用它只改根版本、不碰依赖版本
        new_text, count = re.subn(item["pattern"], replacement, text, count=item.get("count", 0))
        if count == 0:
            results.append({"file": relative_path, "status": "no_match", "replacements": 0})
            has_failure = True
            continue

        if not args.dry_run:
            write_text_keep_newline(path, new_text)
        status = "would_update" if args.dry_run else "updated"
        results.append({"file": relative_path, "status": status, "replacements": count})

    summary = {
        "ok": not has_failure,
        "project": config.get("project", ""),
        "current_version": current,
        "new_version": version,
        "dry_run": args.dry_run,
        "files": results,
    }
    print(json.dumps(summary, ensure_ascii=False, indent=2))
    sys.exit(0 if not has_failure else 1)


if __name__ == "__main__":
    main()
