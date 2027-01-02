import React, { useEffect, useMemo, useState, type PointerEvent } from "react";
import qrAlipay from "../assets/qr-alipay.png";
import qrWechat from "../assets/qr-wechat.png";
import {
  PATRON_ENTRIES,
  PR_CONTRIBUTORS,
  SUPPORT_LINKS,
  rankContributors,
  type PatronEntry
} from "../constants/supportCredits";

interface SupportTabProps {
  onOpenWebsite: (url: string) => void;
  onGoLogs?: () => void;
}

const PR_COLLAPSE_LIMIT = 5;
const MARQUEE_THRESHOLD = 6;

const GHOST_SLOTS = [
  {
    serial: "001",
    title: "NO.001 · 虚位以待",
    quote: "第一块纪念铭牌已铸好，等待第一位为爱发电的同行者点亮。",
    fadeClass: ""
  },
  {
    serial: "002",
    title: "NO.002 · 待铭刻",
    quote: "记录每一份来自开源同行的心意与认可。",
    fadeClass: "is-fade-2"
  },
  {
    serial: "003",
    title: "NO.003 · 待铭刻",
    quote: "赞赏时备注昵称与一句短寄语即可上墙。",
    fadeClass: "is-fade-3"
  }
];

function BridgeWatermark() {
  return (
    <svg
      className="support-plaque-watermark"
      viewBox="0 0 64 64"
      fill="none"
      stroke="currentColor"
      strokeWidth="2.2"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <rect x="10" y="14" width="44" height="36" rx="7" />
      <path d="M18 39c6-12 22-12 28 0" />
      <circle cx="24" cy="25" r="3" />
    </svg>
  );
}

function handlePlaqueMove(e: PointerEvent<HTMLElement>) {
  const el = e.currentTarget;
  const rect = el.getBoundingClientRect();
  if (rect.width <= 0 || rect.height <= 0) return;
  const x = (e.clientX - rect.left) / rect.width;
  const y = (e.clientY - rect.top) / rect.height;
  el.style.setProperty("--mx", `${(x * 100).toFixed(1)}%`);
  el.style.setProperty("--my", `${(y * 100).toFixed(1)}%`);
  el.style.setProperty("--ry", `${((x - 0.5) * 5).toFixed(2)}deg`);
  el.style.setProperty("--rx", `${((0.5 - y) * 4).toFixed(2)}deg`);
}

function handlePlaqueLeave(e: PointerEvent<HTMLElement>) {
  const el = e.currentTarget;
  el.style.setProperty("--rx", "0deg");
  el.style.setProperty("--ry", "0deg");
}

const PatronPlaque: React.FC<{ patron: PatronEntry }> = ({ patron }) => {
  const initial = Array.from(patron.name)[0] || "✦";
  return (
    <article
      className="support-plaque"
      onPointerMove={handlePlaqueMove}
      onPointerLeave={handlePlaqueLeave}
    >
      <span className="support-plaque-edge" aria-hidden="true" />
      <BridgeWatermark />
      <div className="support-plaque-top">
        <div className="support-plaque-main">
          <span className="support-plaque-monogram" aria-hidden="true">
            {initial}
          </span>
          <div className="support-plaque-info">
            <span className="support-plaque-name">{patron.name}</span>
            <span className="support-plaque-date">{patron.date}</span>
          </div>
        </div>
        <span className="support-serial">NO.{patron.serial}</span>
      </div>
      {patron.quote ? (
        <p className="support-plaque-quote" title={patron.quote}>
          「{patron.quote}」
        </p>
      ) : (
        <p className="support-plaque-quote is-quiet">静静为开源点亮一盏灯。</p>
      )}
    </article>
  );
};

export const SupportTab: React.FC<SupportTabProps> = ({ onOpenWebsite, onGoLogs }) => {
  const [lightbox, setLightbox] = useState<"wechat" | "alipay" | null>(null);
  const [prExpanded, setPrExpanded] = useState(false);
  const [marqueePaused, setMarqueePaused] = useState(false);
  const [searchQuery, setSearchQuery] = useState("");

  useEffect(() => {
    if (!lightbox) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") setLightbox(null);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [lightbox]);

  const rankedPrs = useMemo(() => rankContributors(PR_CONTRIBUTORS), []);
  const visiblePrs = prExpanded ? rankedPrs : rankedPrs.slice(0, PR_COLLAPSE_LIMIT);
  const hiddenPrCount = rankedPrs.length - visiblePrs.length;

  const canMarquee = PATRON_ENTRIES.length > MARQUEE_THRESHOLD;
  const normalizedQuery = searchQuery.trim().toLowerCase().replace(/^#/, "");
  const showMarquee = canMarquee && !normalizedQuery;

  const filteredPatrons = useMemo(() => {
    if (!normalizedQuery) return PATRON_ENTRIES;
    return PATRON_ENTRIES.filter(
      (p) =>
        p.name.toLowerCase().includes(normalizedQuery) ||
        p.serial.includes(normalizedQuery) ||
        (p.quote ?? "").toLowerCase().includes(normalizedQuery)
    );
  }, [normalizedQuery]);

  const { row1, row2 } = useMemo(() => {
    const first: PatronEntry[] = [];
    const second: PatronEntry[] = [];
    PATRON_ENTRIES.forEach((item, idx) => {
      if (idx % 2 === 0) first.push(item);
      else second.push(item);
    });
    return { row1: first, row2: second };
  }, []);

  return (
    <div className="support-wrap">
      {/* 1. 置顶：免费开源、协议与免责声明 */}
      <section className="card support-hero" aria-label="免费开源声明">
        <div className="support-hero-head">
          <div className="support-hero-badges">
            <span className="support-badge is-free">永久免费开源</span>
            <span className="support-badge is-license">GNU AGPL-3.0</span>
            <span className="support-badge is-local">不提供 API</span>
          </div>
          <h2 className="support-hero-title">开源声明与使用须知</h2>
        </div>

        <ul className="support-rules">
          <li>
            <strong>纯免费本地工具，拒绝倒卖：</strong>
            CanvasBridge · PS AI 修图工具全部功能免费使用，无会员、无付费墙、无任何隐藏解锁项。如你是付费购买所得，请立即申请退款并举报。
          </li>
          <li>
            <strong>遵守 AGPL-3.0，禁止套皮售卖：</strong>
            欢迎个人免费使用、学习、二开与提交 PR；任何修改后的再分发、换皮打包或对外提供服务，均须严格遵守{" "}
            <button
              type="button"
              className="support-inline-link"
              onClick={() => onOpenWebsite(SUPPORT_LINKS.license)}
            >
              GNU AGPL-3.0
            </button>{" "}
            协议并同步公开完整源代码，<strong>严禁闭源套皮、二次打包商业售卖</strong>。
          </li>
          <li>
            <strong>只提供「手脚」，不提供 API：</strong>
            软件内置了多家主流厂商与中转预设仅方便快速填写，但<strong>作者不提供、不代购、不售卖任何 API Key 或算力积分，也不设中转服务器与抽成</strong>；所有调用由本机直连你自备的云端 API 或本地 SD WebUI / ComfyUI。
          </li>
        </ul>

        <div className="support-official-links">
          <button
            type="button"
            className="btn btn-xs btn-tint"
            onClick={() => onOpenWebsite(SUPPORT_LINKS.repo)}
          >
            GitHub 开源主仓 ↗
          </button>
          <button
            type="button"
            className="btn btn-xs"
            onClick={() => onOpenWebsite(SUPPORT_LINKS.siteCn)}
          >
            国内镜像站 ↗
          </button>
          <button
            type="button"
            className="btn btn-xs"
            onClick={() => onOpenWebsite(SUPPORT_LINKS.giteeReleases)}
          >
            Gitee 国内下载 ↗
          </button>
          <button
            type="button"
            className="btn btn-xs"
            onClick={() => onOpenWebsite(SUPPORT_LINKS.license)}
          >
            AGPL-3.0 全文 ↗
          </button>
        </div>
      </section>

      {/* 2. 中部双列：自愿请作者喝咖啡 + 开放共创 */}
      <div className="support-top-grid">
        {/* 自愿赞赏 */}
        <section className="card support-card" aria-label="自愿赞赏">
          <div className="support-sec-head">
            <div className="support-sec-left">
              <h3 className="support-sec-title">自愿请作者喝杯咖啡</h3>
              <span className="support-sec-sub">点击二维码可放大</span>
            </div>
          </div>

          <div className="support-qr-pair">
            <button
              type="button"
              className="support-qr-card is-wechat"
              onClick={() => setLightbox("wechat")}
              aria-label="放大查看微信赞赏码"
            >
              <span className="support-qr-channel">
                <svg width="13" height="13" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
                  <path d="M9.5 4C5.36 4 2 6.69 2 10c0 1.89 1.08 3.57 2.78 4.67L4 17.5l3.1-1.55c.77.22 1.57.34 2.4.34.33 0 .66-.02.98-.06A5.6 5.6 0 0 1 10 14c0-3.31 3.13-6 7-6 .35 0 .7.03 1.04.07C17.28 5.66 13.73 4 9.5 4zm7.5 5.5c-3.31 0-6 2.13-6 4.75s2.69 4.75 6 4.75c.69 0 1.35-.1 1.97-.28L21.5 20l-.65-2.32C22.17 16.82 23 15.6 23 14.25c0-2.62-2.69-4.75-6-4.75z" />
                </svg>
                微信赞赏
              </span>
              <div className="support-qr-frame">
                <img src={qrWechat} alt="微信赞赏码" draggable={false} />
              </div>
              <span className="support-qr-caption">点击放大扫码</span>
            </button>

            <button
              type="button"
              className="support-qr-card is-alipay"
              onClick={() => setLightbox("alipay")}
              aria-label="放大查看支付宝收款码"
            >
              <span className="support-qr-channel">
                <svg width="13" height="13" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
                  <rect x="3" y="3" width="18" height="18" rx="4.5" />
                  <path
                    d="M8.2 9.2h7.6M12 7.2v2m-4.2 2.4h8.4c-.5 2.2-2.2 4.1-4.8 5.1-1.7.6-3.4.3-3.9-.8-.4-1 .5-2.1 2.2-2.3 1.9-.2 4.3.7 7.1 2.4"
                    stroke="#fff"
                    strokeWidth="1.5"
                    fill="none"
                    strokeLinecap="round"
                  />
                </svg>
                支付宝
              </span>
              <div className="support-qr-frame">
                <img src={qrAlipay} alt="支付宝收款码" draggable={false} />
              </div>
              <span className="support-qr-caption">点击放大扫码</span>
            </button>
          </div>

          <p className="support-note">
            <strong>纯属自愿：</strong>
            不解锁隐藏功能、不构成商业服务。赞赏时备注昵称（可附一句短留言），将收录进下方致谢铭牌。
          </p>
        </section>

        {/* 开放共创 */}
        <section className="card support-card support-cocreate-card" aria-label="开放共创与代码致谢">
          <div className="support-sec-head">
            <div className="support-sec-left">
              <h3 className="support-sec-title">开放共创</h3>
              <span className="support-sec-count">{rankedPrs.length} 位贡献者</span>
            </div>
            <span className="support-sec-sub">欢迎一起完善</span>
          </div>

          <p className="support-cocreate-desc">
            已按标准协议内置 17 家供应商预设与本地引擎 SD WebUI / Forge、ComfyUI，受限于账号与显卡环境尚未逐家全量实测。欢迎提交报错日志、新增平台适配、优化 UXP 桥接或界面体验！
          </p>

          <div className="support-cocreate-actions">
            <button
              type="button"
              className="btn btn-xs btn-sky"
              onClick={() => onOpenWebsite(SUPPORT_LINKS.issues)}
            >
              反馈问题 / 提 Issue ↗
            </button>
            <button
              type="button"
              className="btn btn-xs btn-tint"
              onClick={() => onOpenWebsite(SUPPORT_LINKS.pulls)}
            >
              参与代码共创 PR ↗
            </button>
            {onGoLogs && (
              <button type="button" className="btn btn-xs" onClick={onGoLogs}>
                去日志页复制报错
              </button>
            )}
          </div>

          {rankedPrs.length === 0 ? (
            <div className="support-pr-empty">
              <span className="support-pr-empty-icon" aria-hidden="true">
                ✦
              </span>
              <div>
                <strong>虚位以待 · 期待第一位共创同行者</strong>
                <p>提交并合入 Pull Request 后，你的 GitHub ID 与贡献主题将按贡献度永久收录在此。</p>
              </div>
            </div>
          ) : (
            <div className="support-pr-wall">
              {visiblePrs.map((item, idx) => {
                const badge = item.prs.length > 1 ? `${item.prs.length} PR` : `PR ${item.prs[0]}`;
                return (
                  <button
                    key={item.handle}
                    type="button"
                    className="support-pr-chip"
                    title={item.prs.join(" · ")}
                    onClick={() => onOpenWebsite(item.url)}
                  >
                    {rankedPrs.length > 2 && <span className="support-pr-rank">#{idx + 1}</span>}
                    <span className="support-pr-tag">{badge}</span>
                    <strong>{item.handle}</strong>
                    <span className="support-pr-topic">{item.topic}</span>
                  </button>
                );
              })}
              {rankedPrs.length > PR_COLLAPSE_LIMIT && (
                <button
                  type="button"
                  className="btn btn-xs"
                  onClick={() => setPrExpanded((v) => !v)}
                >
                  {prExpanded ? "收起 ▴" : `+${hiddenPrCount} 更多 ▾`}
                </button>
              )}
            </div>
          )}
        </section>
      </div>

      {/* 3. 下半区：为爱发电 · 致谢铭牌墙 */}
      <section className="card support-patron-stage" aria-label="为爱发电致谢铭牌墙">
        <div className="support-sec-head">
          <div className="support-sec-left">
            <h3 className="support-sec-title">为爱发电 · 致谢铭牌</h3>
            <span className="support-sec-count">{PATRON_ENTRIES.length} 位同行者</span>
            <span className="support-sec-sub">按支持先后统一编号</span>
          </div>

          <div className="support-patron-tools">
            {showMarquee && (
              <button
                type="button"
                className="btn btn-xs"
                aria-pressed={marqueePaused}
                onClick={() => setMarqueePaused((v) => !v)}
              >
                {marqueePaused ? "继续滚动" : "暂停滚动"}
              </button>
            )}
            {canMarquee && (
              <input
                type="search"
                className="input support-search"
                value={searchQuery}
                onChange={(e) => setSearchQuery(e.target.value)}
                placeholder="搜昵称或 #001"
                aria-label="搜索支持者昵称或编号"
              />
            )}
          </div>
        </div>

        {PATRON_ENTRIES.length === 0 ? (
          <div className="support-empty">
            <div className="support-plaque-grid">
              {GHOST_SLOTS.map((slot) => (
                <article
                  key={slot.serial}
                  className={`support-plaque is-ghost ${slot.fadeClass}`.trim()}
                  onPointerMove={handlePlaqueMove}
                  onPointerLeave={handlePlaqueLeave}
                >
                  <span className="support-plaque-edge" aria-hidden="true" />
                  <BridgeWatermark />
                  <div className="support-plaque-top">
                    <div className="support-plaque-main">
                      <span className="support-plaque-monogram" aria-hidden="true">
                        ✦
                      </span>
                      <div className="support-plaque-info">
                        <span className="support-plaque-name">{slot.title}</span>
                        <span className="support-plaque-date">WAITING</span>
                      </div>
                    </div>
                    <span className="support-serial">NO.{slot.serial}</span>
                  </div>
                  <p className="support-plaque-quote is-quiet">{slot.quote}</p>
                </article>
              ))}
            </div>
            <p className="support-empty-hint">
              所有功能永久免费开放 · 如果这个工具帮到了你，点个 Star、分享给同好，或自愿请喝杯咖啡备注昵称点亮专属铭牌
            </p>
          </div>
        ) : showMarquee ? (
          <div className={`support-marquee ${marqueePaused ? "is-paused" : ""}`}>
            <div className="support-marquee-row">
              <div
                className="support-marquee-track"
                style={{ ["--dur" as string]: `${Math.max(24, row1.length * 4.4).toFixed(1)}s` }}
              >
                {[...row1, ...row1].map((p, idx) => (
                  <PatronPlaque key={`r1-${p.serial}-${idx}`} patron={p} />
                ))}
              </div>
            </div>
            {row2.length > 0 && (
              <div className="support-marquee-row is-reverse">
                <div
                  className="support-marquee-track"
                  style={{ ["--dur" as string]: `${Math.max(26, row2.length * 4.8).toFixed(1)}s` }}
                >
                  {[...row2, ...row2].map((p, idx) => (
                    <PatronPlaque key={`r2-${p.serial}-${idx}`} patron={p} />
                  ))}
                </div>
              </div>
            )}
          </div>
        ) : filteredPatrons.length === 0 ? (
          <p className="support-no-match">没有匹配「{searchQuery}」的铭牌</p>
        ) : (
          <div className="support-plaque-grid">
            {filteredPatrons.map((p) => (
              <PatronPlaque key={p.serial} patron={p} />
            ))}
          </div>
        )}
      </section>

      <p className="support-trademark">
        商标声明：界面涉及的第三方品牌名称与图标仅用于标识接口兼容关系，其商标权归各自权利方所有，与本项目无官方关联或背书。
      </p>

      {/* 收款码高清放大灯箱 */}
      {lightbox && (
        <div
          className="support-lightbox"
          role="dialog"
          aria-modal="true"
          aria-label="收款码放大预览"
          onClick={() => setLightbox(null)}
        >
          <div className="support-lightbox-box" onClick={(e) => e.stopPropagation()}>
            <strong className="support-lightbox-title">
              {lightbox === "wechat" ? "微信赞赏" : "支付宝赞赏"}
            </strong>
            <div className="support-lightbox-qr">
              <img
                src={lightbox === "wechat" ? qrWechat : qrAlipay}
                alt={lightbox === "wechat" ? "微信赞赏码" : "支付宝收款码"}
                draggable={false}
              />
            </div>
            <p className="support-lightbox-sub">
              {lightbox === "wechat"
                ? "微信扫一扫 · 付款备注昵称即可点亮致谢铭牌"
                : "支付宝扫一扫 · 付款备注昵称即可点亮致谢铭牌"}
            </p>
            <button
              type="button"
              className="btn btn-sm btn-primary"
              onClick={() => setLightbox(null)}
            >
              关闭
            </button>
          </div>
        </div>
      )}
    </div>
  );
};
