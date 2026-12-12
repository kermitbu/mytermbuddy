import { readFile, writeFile } from "node:fs/promises";
import { basename } from "node:path";

export interface AtomGitConfig {
  apiBase?: string;
  token?: string;
  owner?: string;
  repo?: string;
}

export interface Tag {
  name: string;
  message?: string;
  commit?: { sha: string; date: string };
}

export interface ReleaseAsset {
  name: string;
  type?: string;
  browser_download_url: string;
}

export interface Release {
  tag_name: string;
  name: string;
  body: string;
  target_commitish?: string;
  prerelease?: boolean;
  release_status?: "pre" | "latest";
  created_at?: string;
  author?: Record<string, unknown>;
  assets?: ReleaseAsset[];
}

export interface UploadTarget {
  url: string;
  headers: Record<string, string>;
}

export interface UploadResult {
  name: string;
  size: number;
}

type Query = Record<string, string | number | boolean | undefined>;

const DEFAULT_API_BASE = "https://api.atomgit.com";

export class AtomGitError extends Error {
  readonly status: number;
  readonly detail?: string;

  constructor(message: string, status = 0, detail?: string) {
    super(message);
    this.name = "AtomGitError";
    this.status = status;
    this.detail = detail;
  }
}

function encodeSegment(value: string): string {
  return value.split("/").map(encodeURIComponent).join("%2F");
}

export class AtomGitClient {
  private readonly apiBase: string;

  constructor(private readonly config: AtomGitConfig) {
    this.apiBase = (config.apiBase ?? DEFAULT_API_BASE).replace(/\/+$/, "");
  }

  private repoPath(owner?: string, repo?: string): string {
    const resolvedOwner = owner ?? this.config.owner;
    const resolvedRepo = repo ?? this.config.repo;
    if (!resolvedOwner || !resolvedRepo) {
      throw new AtomGitError(
        "缺少仓库坐标：请在调用参数中提供 owner/repo，或设置 ATOMGIT_OWNER / ATOMGIT_REPO 环境变量",
      );
    }
    return `/repos/${encodeSegment(resolvedOwner)}/${encodeURIComponent(resolvedRepo)}`;
  }

  private ensureToken(): string {
    if (!this.config.token) {
      throw new AtomGitError(
        "缺少访问令牌：请设置 ATOMGIT_TOKEN 环境变量（AtomGit 个人访问令牌）",
      );
    }
    return this.config.token;
  }

  private async request<T>(
    method: string,
    path: string,
    options: { query?: Query; body?: unknown; timeoutMs?: number } = {},
  ): Promise<T> {
    const url = new URL(`${this.apiBase}/api/v5${path}`);
    for (const [key, value] of Object.entries(options.query ?? {})) {
      if (value !== undefined && value !== "") url.searchParams.set(key, String(value));
    }
    if (this.config.token) url.searchParams.set("access_token", this.config.token);

    const response = await fetch(url, {
      method,
      headers: {
        Accept: "application/json",
        ...(options.body === undefined ? {} : { "Content-Type": "application/json" }),
      },
      body: options.body === undefined ? undefined : JSON.stringify(options.body),
      signal: AbortSignal.timeout(options.timeoutMs ?? 30_000),
    });

    const text = await response.text();
    if (!response.ok) throw toAtomGitError(response.status, text);

    return (text ? JSON.parse(text) : undefined) as T;
  }

  async createTag(
    owner: string | undefined,
    repo: string | undefined,
    tag: { tag_name: string; refs?: string; tag_message?: string },
  ): Promise<Tag> {
    this.ensureToken();
    return this.request<Tag>("POST", `${this.repoPath(owner, repo)}/tags`, {
      body: { refs: tag.refs ?? "main", tag_name: tag.tag_name, tag_message: tag.tag_message ?? "" },
    });
  }

  async listTags(owner?: string, repo?: string, page = 1, perPage = 100): Promise<Tag[]> {
    return this.request<Tag[]>("GET", `${this.repoPath(owner, repo)}/tags`, {
      query: { page, per_page: perPage },
    });
  }

  async deleteTag(owner: string | undefined, repo: string | undefined, tagName: string): Promise<void> {
    this.ensureToken();
    await this.request<void>("DELETE", `${this.repoPath(owner, repo)}/tags/${encodeURIComponent(tagName)}`);
  }

  async listReleases(
    owner?: string,
    repo?: string,
    options: { page?: number; per_page?: number; direction?: "asc" | "desc" } = {},
  ): Promise<Release[]> {
    return this.request<Release[]>("GET", `${this.repoPath(owner, repo)}/releases`, {
      query: { page: options.page ?? 1, per_page: options.per_page ?? 20, direction: options.direction },
    });
  }

  async getRelease(owner: string | undefined, repo: string | undefined, tagName: string): Promise<Release> {
    return this.request<Release>("GET", `${this.repoPath(owner, repo)}/releases/${encodeURIComponent(tagName)}`);
  }

  async getLatestRelease(owner?: string, repo?: string): Promise<Release | null> {
    try {
      return await this.request<Release>("GET", `${this.repoPath(owner, repo)}/releases/latest`);
    } catch (error) {
      if (!(error instanceof AtomGitError && error.status === 404)) throw error;
      const releases = await this.listReleases(owner, repo, { per_page: 1, direction: "desc" });
      return releases[0] ?? null;
    }
  }

  async createRelease(
    owner: string | undefined,
    repo: string | undefined,
    release: {
      tag_name: string;
      name: string;
      body: string;
      target_commitish?: string;
      release_status?: "latest" | "pre";
    },
  ): Promise<Release> {
    this.ensureToken();
    return this.request<Release>("POST", `${this.repoPath(owner, repo)}/releases`, {
      body: {
        tag_name: release.tag_name,
        name: release.name,
        body: release.body,
        target_commitish: release.target_commitish,
        release_status: release.release_status,
      },
    });
  }

  async updateRelease(
    owner: string | undefined,
    repo: string | undefined,
    tagName: string,
    update: { name?: string; body?: string; release_status?: "latest" | "pre" },
  ): Promise<Release> {
    this.ensureToken();
    let { name, body } = update;
    if (name === undefined || body === undefined) {
      const current = await this.getRelease(owner, repo, tagName);
      name = name ?? current.name ?? tagName;
      body = body ?? current.body ?? "";
    }
    return this.request<Release>("PATCH", `${this.repoPath(owner, repo)}/releases/${encodeURIComponent(tagName)}`, {
      body: { name, body, release_status: update.release_status },
    });
  }

  async getUploadTarget(
    owner: string | undefined,
    repo: string | undefined,
    tagName: string,
    fileName: string,
  ): Promise<UploadTarget> {
    return this.request<UploadTarget>(
      "GET",
      `${this.repoPath(owner, repo)}/releases/${encodeURIComponent(tagName)}/upload_url`,
      { query: { file_name: fileName } },
    );
  }

  async uploadAsset(
    owner: string | undefined,
    repo: string | undefined,
    tagName: string,
    filePath: string,
    fileName?: string,
  ): Promise<UploadResult> {
    this.ensureToken();
    const name = fileName ?? basename(filePath);
    const target = await this.getUploadTarget(owner, repo, tagName, name);
    const data = await readFile(filePath);

    const response = await fetch(target.url, {
      method: "PUT",
      headers: target.headers,
      body: data,
      signal: AbortSignal.timeout(30 * 60_000),
    });

    if (!response.ok) {
      const text = await response.text();
      throw new AtomGitError(
        `上传附件 ${name} 失败：HTTP ${response.status}`,
        response.status,
        text.slice(0, 500),
      );
    }

    return { name, size: data.byteLength };
  }

  async downloadAsset(
    owner: string | undefined,
    repo: string | undefined,
    tagName: string,
    fileName: string,
    savePath: string,
  ): Promise<{ path: string; size: number }> {
    const url = new URL(
      `${this.apiBase}/api/v5${this.repoPath(owner, repo)}/releases/${encodeURIComponent(tagName)}/attach_files/${encodeURIComponent(fileName)}/download`,
    );
    if (this.config.token) url.searchParams.set("access_token", this.config.token);

    const response = await fetch(url, { signal: AbortSignal.timeout(30 * 60_000) });

    if (!response.ok) {
      const text = await response.text();
      throw new AtomGitError(`下载附件 ${fileName} 失败：HTTP ${response.status}`, response.status, text.slice(0, 500));
    }

    const data = Buffer.from(await response.arrayBuffer());
    await writeFile(savePath, data);
    return { path: savePath, size: data.byteLength };
  }

  async deleteAsset(
    owner: string | undefined,
    repo: string | undefined,
    tagName: string,
    attachFileId: string,
  ): Promise<void> {
    this.ensureToken();
    await this.request<void>(
      "DELETE",
      `${this.repoPath(owner, repo)}/releases/${encodeURIComponent(tagName)}/attach_files/${encodeURIComponent(attachFileId)}`,
    );
  }
}

function toAtomGitError(status: number, text: string): AtomGitError {
  let message = `AtomGit 请求失败：HTTP ${status}`;
  let detail = text.slice(0, 1000);
  try {
    const parsed = JSON.parse(text) as { message?: string; error?: string };
    if (parsed.message) message = `${message} - ${parsed.message}`;
    else if (parsed.error) message = `${message} - ${parsed.error}`;
  } catch {
    // 非 JSON 响应保留原始文本作为详细信息
  }
  return new AtomGitError(message, status, detail);
}
