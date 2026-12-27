#!/usr/bin/env node
// AtomGit 发版 MCP（stdio）。
// 环境变量：ATOMGIT_TOKEN（个人访问令牌，必填），ATOMGIT_OWNER / ATOMGIT_REPO（默认仓库坐标），
// ATOMGIT_API_BASE（默认 https://api.atomgit.com）。缺失时读取同目录上级的 .env.local。

import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

import { McpServer } from "@modelcontextprotocol/sdk/server/mcp.js";
import { StdioServerTransport } from "@modelcontextprotocol/sdk/server/stdio.js";
import { z } from "zod";

import { AtomGitClient, AtomGitError, type Release } from "./client.js";

function loadEnvFile(): void {
  const envPath = join(dirname(fileURLToPath(import.meta.url)), "..", ".env.local");
  let content: string;
  try {
    content = readFileSync(envPath, "utf8");
  } catch {
    return;
  }
  for (const rawLine of content.split(/\r?\n/)) {
    const line = rawLine.trim();
    if (!line || line.startsWith("#")) continue;
    const separator = line.indexOf("=");
    if (separator <= 0) continue;
    const key = line.slice(0, separator).trim();
    const value = line.slice(separator + 1).trim().replace(/^["']|["']$/g, "");
    if (!(key in process.env)) process.env[key] = value;
  }
}

loadEnvFile();

const client = new AtomGitClient({
  apiBase: process.env.ATOMGIT_API_BASE,
  token: process.env.ATOMGIT_TOKEN,
  owner: process.env.ATOMGIT_OWNER,
  repo: process.env.ATOMGIT_REPO,
});

const server = new McpServer({ name: "atomgit-mcp", version: "0.1.0" });

const repoSchema = {
  owner: z.string().optional().describe("仓库所属空间地址（如 kermitbuxk）；默认读取 ATOMGIT_OWNER"),
  repo: z.string().optional().describe("仓库路径（如 mytermbuddy）；默认读取 ATOMGIT_REPO"),
};

type ToolResult = {
  content: { type: "text"; text: string }[];
  isError?: boolean;
};

function result(data: unknown, isError = false): ToolResult {
  return {
    content: [{ type: "text", text: typeof data === "string" ? data : JSON.stringify(data, null, 2) }],
    ...(isError ? { isError } : {}),
  };
}

function failure(error: unknown): ToolResult {
  if (error instanceof AtomGitError) {
    const lines = [error.message];
    if (error.detail) lines.push(error.detail);
    return result(lines.join("\n"), true);
  }
  return result(error instanceof Error ? error.message : String(error), true);
}

async function run(fn: () => Promise<unknown>): Promise<ToolResult> {
  try {
    return result(await fn());
  } catch (error) {
    return failure(error);
  }
}

server.registerTool(
  "list_tags",
  {
    title: "列出仓库标签",
    description: "列出 AtomGit 仓库的 Tag，用于确认待发布版本号是否已被占用。",
    inputSchema: {
      ...repoSchema,
      page: z.number().int().positive().optional().describe("页码，默认 1"),
      per_page: z.number().int().positive().max(100).optional().describe("每页数量，默认 100"),
    },
  },
  async ({ owner, repo, page, per_page }) =>
    run(() => client.listTags(owner, repo, page ?? 1, per_page ?? 100)),
);

server.registerTool(
  "create_tag",
  {
    title: "创建 Tag",
    description: "在指定提交或分支上创建 Tag。Release 依附于 Tag，发版前需要先有标签。",
    inputSchema: {
      ...repoSchema,
      tag_name: z.string().min(1).describe("标签名，如 v0.8.3"),
      refs: z.string().optional().describe("起点分支或提交 SHA，默认 main"),
      tag_message: z.string().optional().describe("标签描述"),
    },
  },
  async ({ owner, repo, tag_name, refs, tag_message }) =>
    run(() => client.createTag(owner, repo, { tag_name, refs, tag_message })),
);

server.registerTool(
  "delete_tag",
  {
    title: "删除 Tag",
    description: "删除仓库中的 Tag。仅用于清理错误发布的版本，操作不可撤销。",
    inputSchema: {
      ...repoSchema,
      tag_name: z.string().min(1).describe("要删除的标签名"),
    },
  },
  async ({ owner, repo, tag_name }) =>
    run(async () => {
      await client.deleteTag(owner, repo, tag_name);
      return { deleted: tag_name };
    }),
);

server.registerTool(
  "list_releases",
  {
    title: "列出 Release",
    description: "分页列出仓库的 Release，默认按接口顺序返回。",
    inputSchema: {
      ...repoSchema,
      page: z.number().int().positive().optional().describe("页码，默认 1"),
      per_page: z.number().int().positive().max(100).optional().describe("每页数量，默认 20"),
      direction: z.enum(["asc", "desc"]).optional().describe("按创建时间升序或降序"),
    },
  },
  async ({ owner, repo, page, per_page, direction }) =>
    run(() => client.listReleases(owner, repo, { page, per_page, direction })),
);

server.registerTool(
  "get_release",
  {
    title: "获取指定 Release",
    description: "按 Tag 名称获取单个 Release 的详情与已上传附件列表。",
    inputSchema: {
      ...repoSchema,
      tag_name: z.string().min(1).describe("Release 对应的标签名"),
    },
  },
  async ({ owner, repo, tag_name }) => run(() => client.getRelease(owner, repo, tag_name)),
);

server.registerTool(
  "get_latest_release",
  {
    title: "获取最新 Release",
    description: "获取仓库最新的 Release；仓库没有任何 Release 时返回 null。",
    inputSchema: { ...repoSchema },
  },
  async ({ owner, repo }) => run(() => client.getLatestRelease(owner, repo)),
);

server.registerTool(
  "create_release",
  {
    title: "创建 Release",
    description:
      "基于已有或新标签创建 Release。若 Tag 不存在，可传 target_commitish 指定分支或提交由服务端自动建标签。",
    inputSchema: {
      ...repoSchema,
      tag_name: z.string().min(1).describe("标签名，如 v0.8.3"),
      name: z.string().min(1).describe("Release 标题"),
      body: z.string().describe("Release 说明（支持 Markdown）"),
      target_commitish: z.string().optional().describe("分支名或提交 SHA；Tag 不存在时用于新建标签"),
      release_status: z.enum(["latest", "pre"]).optional().describe("latest 正式版本 / pre 预发布"),
    },
  },
  async ({ owner, repo, tag_name, name, body, target_commitish, release_status }) =>
    run(() => client.createRelease(owner, repo, { tag_name, name, body, target_commitish, release_status })),
);

server.registerTool(
  "update_release",
  {
    title: "更新 Release",
    description: "修改 Release 的标题、说明或发布状态；未传的字段保持原值。",
    inputSchema: {
      ...repoSchema,
      tag_name: z.string().min(1).describe("Release 对应的标签名"),
      name: z.string().min(1).optional().describe("新的 Release 标题"),
      body: z.string().optional().describe("新的 Release 说明（Markdown）"),
      release_status: z.enum(["latest", "pre"]).optional().describe("latest 正式版本 / pre 预发布"),
    },
  },
  async ({ owner, repo, tag_name, name, body, release_status }) =>
    run(() => client.updateRelease(owner, repo, tag_name, { name, body, release_status })),
);

server.registerTool(
  "upload_release_asset",
  {
    title: "上传 Release 附件",
    description:
      "把本地文件作为附件上传到指定 Release（先取 upload_url，再 PUT 到对象存储）。适合上传 exe/msi/dmg/zip 等构建产物。",
    inputSchema: {
      ...repoSchema,
      tag_name: z.string().min(1).describe("Release 对应的标签名"),
      file_path: z.string().min(1).describe("本地文件绝对路径"),
      file_name: z.string().optional().describe("附件显示名；默认取文件名"),
    },
  },
  async ({ owner, repo, tag_name, file_path, file_name }) =>
    run(() => client.uploadAsset(owner, repo, tag_name, file_path, file_name)),
);

server.registerTool(
  "download_release_asset",
  {
    title: "下载 Release 附件",
    description: "下载指定 Release 的附件到本地，用于校验已上传产物是否可访问。",
    inputSchema: {
      ...repoSchema,
      tag_name: z.string().min(1).describe("Release 对应的标签名"),
      file_name: z.string().min(1).describe("附件文件名"),
      save_path: z.string().min(1).describe("保存到的本地绝对路径"),
    },
  },
  async ({ owner, repo, tag_name, file_name, save_path }) =>
    run(() => client.downloadAsset(owner, repo, tag_name, file_name, save_path)),
);

server.registerTool(
  "delete_release_asset",
  {
    title: "删除 Release 附件",
    description: "按附件 ID 删除 Release 附件。附件 ID 可从 get_release 结果的 assets 中获取。",
    inputSchema: {
      ...repoSchema,
      tag_name: z.string().min(1).describe("Release 对应的标签名"),
      attach_file_id: z.string().min(1).describe("附件 ID（不是文件名）"),
    },
  },
  async ({ owner, repo, tag_name, attach_file_id }) =>
    run(async () => {
      await client.deleteAsset(owner, repo, tag_name, attach_file_id);
      return { deleted: attach_file_id };
    }),
);

server.registerTool(
  "publish_release",
  {
    title: "一键发版",
    description:
      "组合操作：确保 Tag 存在 → 创建或更新 Release → 依次上传构建产物。适合把 MyTermBuddy 安装包一次性发布到 AtomGit。",
    inputSchema: {
      ...repoSchema,
      tag_name: z.string().min(1).describe("版本标签名，如 v0.8.3"),
      name: z.string().optional().describe("Release 标题，默认与标签名相同"),
      body: z.string().optional().describe("Release 说明（Markdown），默认空"),
      target_commitish: z.string().optional().describe("分支名或提交 SHA；Tag 不存在时用于新建标签"),
      release_status: z.enum(["latest", "pre"]).optional().describe("latest 正式版本 / pre 预发布，默认 latest"),
      create_tag: z.boolean().optional().describe("标签不存在时是否自动创建，默认 true"),
      refs: z.string().optional().describe("自动创建标签时的起点分支，默认 main"),
      files: z
        .array(
          z.object({
            path: z.string().min(1).describe("本地文件绝对路径"),
            name: z.string().optional().describe("附件显示名"),
          }),
        )
        .optional()
        .describe("待上传的构建产物列表"),
    },
  },
  async ({ owner, repo, tag_name, name, body, target_commitish, release_status, create_tag, refs, files }) => {
    const steps: string[] = [];
    const uploads: { name: string; size: number }[] = [];
    const errors: string[] = [];

    try {
      if (create_tag !== false) {
        try {
          await client.createTag(owner, repo, {
            tag_name,
            refs: refs ?? "main",
            tag_message: `release ${tag_name}`,
          });
          steps.push(`已创建标签 ${tag_name}（基于 ${refs ?? "main"}）`);
        } catch (error) {
          if (error instanceof AtomGitError && [400, 409, 422].includes(error.status)) {
            steps.push(`标签 ${tag_name} 已存在，跳过创建`);
          } else {
            throw error;
          }
        }
      }

      let release: Release;
      try {
        release = await client.createRelease(owner, repo, {
          tag_name,
          name: name ?? tag_name,
          body: body ?? "",
          target_commitish,
          release_status: release_status ?? "latest",
        });
        steps.push(`已创建 Release ${tag_name}`);
      } catch (error) {
        if (error instanceof AtomGitError && [400, 409, 422].includes(error.status)) {
          release = await client.updateRelease(owner, repo, tag_name, {
            name: name ?? tag_name,
            body: body ?? "",
            release_status: release_status ?? "latest",
          });
          steps.push(`Release ${tag_name} 已存在，已更新说明`);
        } else {
          throw error;
        }
      }

      for (const file of files ?? []) {
        try {
          const uploaded = await client.uploadAsset(owner, repo, tag_name, file.path, file.name);
          uploads.push(uploaded);
          steps.push(`已上传 ${uploaded.name}（${uploaded.size} 字节）`);
        } catch (error) {
          const message = error instanceof Error ? error.message : String(error);
          errors.push(`${file.path}: ${message}`);
        }
      }

      const finalRelease = await client.getRelease(owner, repo, tag_name);
      const payload = { steps, uploaded: uploads, errors, release: finalRelease };
      return result(payload, errors.length > 0);
    } catch (error) {
      return failure(error);
    }
  },
);

const transport = new StdioServerTransport();
await server.connect(transport);
