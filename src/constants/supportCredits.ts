export interface ContributorEntry {
  /** GitHub 用户名（带 @） */
  handle: string;
  /** 已合入 PR 编号列表，如 ["#12"] */
  prs: string[];
  /** 贡献权重（PR 数量相同时按此降序） */
  score: number;
  /** 代表性贡献简述 */
  topic: string;
  /** 点击跳转链接 */
  url: string;
}

export interface PatronEntry {
  /** 顺序编号，如 "001" */
  serial: string;
  /** 支持者昵称 */
  name: string;
  /** 支持月份，如 "2026.12" */
  date: string;
  /** 可选短留言 */
  quote?: string;
}

export const SUPPORT_LINKS = {
  repo: "https://github.com/skyblueeelabs/Canvas-Bridge-PS",
  issues: "https://github.com/skyblueeelabs/Canvas-Bridge-PS/issues",
  pulls: "https://github.com/skyblueeelabs/Canvas-Bridge-PS/pulls",
  license: "https://github.com/skyblueeelabs/Canvas-Bridge-PS/blob/main/LICENSE",
  siteCn: "https://1j8rgqux2ygtj.space.mcode.cn",
  siteGlobal: "https://skyblueeelabs.github.io/Canvas-Bridge-PS/",
  giteeReleases: "https://gitee.com/skyblueee_1024/Canvas-Bridge-PS-Releases/releases"
} as const;

/**
 * 代码共创 PR 名单（后续合入社区 PR 后按贡献度追加于此）
 */
export const PR_CONTRIBUTORS: ContributorEntry[] = [];

/**
 * 为爱发电 · 致谢铭牌名单（严格按支持先后从 NO.001 起编号）
 */
export const PATRON_ENTRIES: PatronEntry[] = [];

export function rankContributors(list: ContributorEntry[]): ContributorEntry[] {
  return [...list].sort((a, b) => b.prs.length - a.prs.length || b.score - a.score);
}
