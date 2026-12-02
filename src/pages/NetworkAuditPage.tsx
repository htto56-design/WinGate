import { useEffect, useRef, useState } from "react";
import {
  Copy,
  Globe,
  Loader2,
  MapPin,
  Network,
  Radio,
  RefreshCw,
} from "lucide-react";

import { api, isTauriRuntime, writeClipboardSafe } from "../api/tauri";
import { StatusPill } from "../components/StatusPill";
import { useAppStore } from "../stores/useAppStore";
import { formatDateTime, formatTimeWithSeconds } from "../utils/format";

export function NetworkAuditPage({ onHome = false }: { onHome?: boolean }) {
  const fullReport = useAppStore((s) => s.envReport);
  const [homeReport, setHomeReport] = useState<typeof fullReport>(null);
  const envReport = onHome ? homeReport : fullReport;
  const webrtcReport = useAppStore((s) => s.webrtcReport);
  const inspecting = useAppStore((s) => s.loading.inspectingEnv);
  const runFullEnvCheck = useAppStore((s) => s.runFullEnvCheck);
  const pushToast = useAppStore((s) => s.pushToast);

  // 首次进入页面只自动检测一次（失败不会无限重试，不再一直转圈和弹错误）
  const hasAutoCheckedRef = useRef(false);
  useEffect(() => {
    if (onHome || hasAutoCheckedRef.current) return;
    hasAutoCheckedRef.current = true;
    if (!envReport && !inspecting) {
      void runFullEnvCheck();
    }
  }, [onHome]);

  const gateway = useAppStore((s) => s.gateway.enabled);
  const direct = useAppStore((s) => s.gateway.directMode);
  const entryLost = useAppStore((s) => s.telemetry.appEntryLost);
  const takeoverEnabled = useAppStore((s) => s.forceTakeover.enabled);
  const conflictTunName = useAppStore((s) => s.telemetry.conflictTunName);
  const wingateTunActive = useAppStore((s) => s.telemetry.wingateTunActive);
  const [refresh, setRefresh] = useState(0);
  const [checkingIp, setCheckingIp] = useState(false);
  const [ipError, setIpError] = useState("");
  useEffect(() => {
    if (!onHome || !isTauriRuntime()) return;
    let cancelled = false;
    let inFlight = false;
    const check = async () => {
      if (inFlight || document.hidden) return;
      inFlight = true;
      setCheckingIp(true);
      try {
        const report = await api.networkEnvInspect(true);
        if (!cancelled) { setHomeReport(report); setIpError(""); }
      } catch (e) {
        if (!cancelled) setIpError("查询失败：" + String(e));
      } finally {
        inFlight = false;
        if (!cancelled) setCheckingIp(false);
      }
    };
    void check();
    const timer = window.setInterval(check, 60000);
    document.addEventListener("visibilitychange", check);
    return () => { cancelled = true; window.clearInterval(timer); document.removeEventListener("visibilitychange", check); };
  }, [onHome, gateway, direct, entryLost, takeoverEnabled, conflictTunName, wingateTunActive, refresh]);
  const handleCopyIp = async (ip: string) => {
    if (!ip) return;
    const ok = await writeClipboardSafe(ip);
    pushToast(ok ? "success" : "error", ok ? `已复制地址：${ip}` : "复制失败");
  };

  const domesticIpStr = envReport?.domesticIp.reachable
    ? envReport.domesticIp.ip
    : "";
  const effectiveIpStr = envReport?.effectiveIp.reachable
    ? envReport.effectiveIp.ip
    : "";

  return (
    <div className={onHome ? "hig-card p-3 space-y-2" : "space-y-6"}>
      {/* 顶部标题与刷新检测按钮 */}
      <div className="flex items-center justify-between gap-3 flex-wrap">
        <div className="min-w-0">
          {onHome ? (
            <div className="flex items-center gap-2 flex-wrap">
              <h2 className="text-[14px] font-semibold text-ink">当前被认定的 IP 与归属地</h2>
              <span className="text-[11px] text-ink-secondary tabular-nums">
                {checkingIp
                  ? "正在刷新出口信息…"
                  : envReport
                  ? `更新于 ${formatTimeWithSeconds(envReport.checkedAt)} · 每 60 秒自动刷新`
                  : "等待初次检测"}
              </span>
              {ipError && <span role="status" className="text-[11px] text-[var(--status-red)]">{ipError}</span>}
            </div>
          ) : (
            <>
              <h2 className="text-[15px] font-semibold">检查网络</h2>
              <p className="text-xs text-ink-secondary mt-0.5">查看电脑的网络出口、域名解析和浏览器网络检测结果。</p>
            </>
          )}
        </div>

        <button
          type="button"
          disabled={onHome ? checkingIp : inspecting}
          onClick={() => onHome ? setRefresh(n => n + 1) : void runFullEnvCheck()}
          className={`inline-flex items-center gap-1.5 rounded-control bg-[var(--accent)] hover:bg-[var(--accent-hover)] disabled:opacity-60 text-white font-medium transition-colors ${onHome ? "px-2.5 py-1 text-[12px]" : "px-4 py-2 text-[14px]"}`}
        >
          {(onHome ? checkingIp : inspecting) ? (
            <Loader2 className="w-3.5 h-3.5 animate-spin" />
          ) : (
            <RefreshCw className="w-3.5 h-3.5" strokeWidth={1.75} />
          )}
          {(onHome ? checkingIp : inspecting) ? "正在检查…" : envReport || webrtcReport ? "重新检测" : "开始检查"}
        </button>
      </div>

      {!onHome && <>
      {/* 当前出口状态简条（不再重复堆叠总览页的接管开关） */}
      <section className="hig-card px-5 py-4 flex items-center justify-between gap-4 flex-wrap">
        <div className="space-y-1 min-w-0">
          <div className="text-[15px] font-semibold text-ink">
            {inspecting && !envReport
              ? "正在检测当前网络出口与归属地..."
              : envReport?.routeModeSummary || "点击右上角「重新检测」开始查询"}
          </div>
          <div className="text-[12px] text-ink-secondary">
            {envReport
              ? `检测时间：${formatDateTime(envReport.checkedAt)}`
              : "纯只读查询，不会改动 Windows 防火墙或任何系统设置"}
          </div>
        </div>

        {envReport?.detectedSystemProxy && (
          <StatusPill tone="amber" dot className="tabular-nums">
            系统代理 {envReport.detectedSystemProxy}
          </StatusPill>
        )}
      </section>

      </>}
      {/* 1. 当前被认定的 IP 在哪儿（双出口对比） */}
      <section className="space-y-2.5">
        {!onHome && <div className="flex items-center gap-2">
          <MapPin className="w-4 h-4 text-[var(--accent)]" strokeWidth={1.75} />
          <h2 className="text-[15px] font-semibold text-ink">
            当前被认定的 IP 与归属地
          </h2>
        </div>}

        {onHome ? (
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
            {/* 首页极紧凑：实际出口 */}
            <div className="rounded-control bg-sidebar/70 border border-[var(--accent)]/35 px-3 py-2 space-y-1.5">
              <div className="flex items-center justify-between gap-2 text-[11px]">
                <span className="font-medium text-ink-secondary">实际出口（网站认定）</span>
                {envReport?.cloudflareCountry && (
                  <StatusPill tone="blue" className="text-[10px] px-1.5 py-0.5">
                    CF：{envReport.cloudflareCountry}
                  </StatusPill>
                )}
              </div>
              {checkingIp && !envReport ? (
                <div className="py-1 flex items-center gap-1.5 text-[12px] text-ink-secondary">
                  <Loader2 className="w-3.5 h-3.5 animate-spin" />正在探测出口...
                </div>
              ) : envReport?.effectiveIp.reachable ? (
                <div className="flex items-center justify-between gap-2">
                  <div className="flex items-center gap-2 min-w-0 flex-1">
                    <span className="text-[20px] leading-none shrink-0">{envReport.effectiveIp.flag || "🌐"}</span>
                    <div className="min-w-0">
                      <div className="text-[13.5px] font-semibold text-ink truncate">
                        {[
                          envReport.effectiveIp.country,
                          envReport.effectiveIp.region,
                          envReport.effectiveIp.city,
                        ]
                          .filter(Boolean)
                          .filter((v, idx, arr) => arr.indexOf(v) === idx)
                          .join(" · ") || "已连接"}
                      </div>
                      <div className="text-[11px] text-ink-secondary truncate">
                        {envReport.effectiveIp.isp ? `运营商：${envReport.effectiveIp.isp}` : "海外/代理出口"}
                      </div>
                    </div>
                  </div>
                  <div className="shrink-0 inline-flex items-center gap-1 px-2 py-1 rounded-[7px] bg-surface border border-hairline">
                    <span className="text-[12.5px] font-semibold text-ink tabular-nums select-text">
                      {envReport.effectiveIp.ip}
                    </span>
                    <button
                      type="button"
                      onClick={() => void handleCopyIp(envReport.effectiveIp.ip)}
                      aria-label="复制实际出口 IP"
                      title="复制实际出口 IP"
                      className="p-0.5 rounded text-ink-secondary hover:text-ink"
                    >
                      <Copy className="w-3 h-3" />
                    </button>
                  </div>
                </div>
              ) : (
                <div className="text-[12px] text-ink-secondary truncate">
                  {envReport?.effectiveIp.detail || "等待检测..."}
                </div>
              )}
            </div>

            {/* 首页极紧凑：本地宽带出口 */}
            <div className="rounded-control bg-sidebar/70 border border-hairline px-3 py-2 space-y-1.5">
              <div className="flex items-center justify-between gap-2 text-[11px]">
                <span className="font-medium text-ink-secondary">本地宽带出口（网卡直连探测）</span>
                <StatusPill tone="neutral" className="text-[10px] px-1.5 py-0.5">直连探测</StatusPill>
              </div>
              {checkingIp && !envReport ? (
                <div className="py-1 flex items-center gap-1.5 text-[12px] text-ink-secondary">
                  <Loader2 className="w-3.5 h-3.5 animate-spin" />正在探测本地宽带...
                </div>
              ) : envReport?.domesticIp.reachable ? (
                <div className="flex items-center justify-between gap-2">
                  <div className="flex items-center gap-2 min-w-0 flex-1">
                    <span className="text-[20px] leading-none shrink-0">{envReport.domesticIp.flag || "🌐"}</span>
                    <div className="min-w-0">
                      <div className="text-[13.5px] font-semibold text-ink truncate">
                        {[
                          envReport.domesticIp.country,
                          envReport.domesticIp.region,
                          envReport.domesticIp.city,
                        ]
                          .filter(Boolean)
                          .filter((v, idx, arr) => arr.indexOf(v) === idx)
                          .join(" · ") || "归属地未知"}
                      </div>
                      <div className="text-[11px] text-ink-secondary truncate">
                        {envReport.domesticIp.isp ? `运营商：${envReport.domesticIp.isp}` : "物理宽带出口"}
                      </div>
                    </div>
                  </div>
                  <div className="shrink-0 inline-flex items-center gap-1 px-2 py-1 rounded-[7px] bg-surface border border-hairline">
                    <span className="text-[12.5px] font-semibold text-ink tabular-nums select-text">
                      {envReport.domesticIp.ip}
                    </span>
                    <button
                      type="button"
                      onClick={() => void handleCopyIp(envReport.domesticIp.ip)}
                      aria-label="复制本地宽带 IP"
                      title="复制本地宽带 IP"
                      className="p-0.5 rounded text-ink-secondary hover:text-ink"
                    >
                      <Copy className="w-3 h-3" />
                    </button>
                  </div>
                </div>
              ) : (
                <div className="text-[12px] text-ink-secondary truncate">
                  {envReport?.domesticIp.detail || "等待检测..."}
                </div>
              )}
            </div>
          </div>
        ) : (
        <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
          {/* 当前实际出口（海外/网站认定的位置） */}
          <div className="hig-card p-5 space-y-3 border-[var(--accent)]/35">
            <div className="flex items-center justify-between gap-2">
              <span className="text-[12.5px] font-medium text-ink-secondary">
                当前实际出口（海外网站认定的位置）
              </span>
              {envReport?.cloudflareCountry && (
                <StatusPill tone="blue">
                  Cloudflare 判定：{envReport.cloudflareCountry}
                </StatusPill>
              )}
            </div>

            {(onHome ? checkingIp : inspecting) && !envReport ? (
              <div className="py-5 flex items-center gap-2 text-[13px] text-ink-secondary">
                <Loader2 className="w-4 h-4 animate-spin" />
                正在查询当前出口位置...
              </div>
            ) : envReport?.effectiveIp.reachable ? (
              <>
                <div className="flex items-center gap-3">
                  <span className="text-[28px] leading-none">
                    {envReport.effectiveIp.flag || "🌐"}
                  </span>
                  <div className="min-w-0">
                    <div className="text-[17px] font-semibold text-ink truncate">
                      {[
                        envReport.effectiveIp.country,
                        envReport.effectiveIp.region,
                        envReport.effectiveIp.city,
                      ]
                        .filter(Boolean)
                        .filter((v, idx, arr) => arr.indexOf(v) === idx)
                        .join(" · ") || "已连接"}
                    </div>
                    <div className="text-[12px] text-ink-secondary truncate mt-0.5">
                      运营商：{envReport.effectiveIp.isp || "未知"}
                    </div>
                  </div>
                </div>

                <div className="pt-2.5 border-t border-hairline flex items-center justify-between gap-2">
                  <span className="text-[14px] font-semibold text-ink tabular-nums select-text">
                    {envReport.effectiveIp.ip}
                  </span>
                  <button
                    type="button"
                    onClick={() => void handleCopyIp(envReport.effectiveIp.ip)}
                    className="inline-flex items-center gap-1 px-2.5 py-1 rounded-control bg-sidebar hover:bg-surface-hover text-[12px] text-ink transition-colors"
                  >
                    <Copy className="w-3 h-3 text-ink-secondary" />
                    复制
                  </button>
                </div>
              </>
            ) : (
              <div className="py-3 text-[13px] text-ink-secondary leading-relaxed">
                {envReport?.effectiveIp.detail || "等待检测..."}
              </div>
            )}
          </div>

          {/* 国内宽带直连出口 */}
          <div className="hig-card p-5 space-y-3">
            <div className="flex items-center justify-between gap-2">
              <span className="text-[12.5px] font-medium text-ink-secondary">
                本地宽带出口（绑定网卡探测）
              </span>
              <StatusPill tone="neutral">直连探测</StatusPill>
            </div>

            {inspecting && !envReport ? (
              <div className="py-5 flex items-center gap-2 text-[13px] text-ink-secondary">
                <Loader2 className="w-4 h-4 animate-spin" />
                正在查询国内宽带位置...
              </div>
            ) : envReport?.domesticIp.reachable ? (
              <>
                <div className="flex items-center gap-3">
                  <span className="text-[28px] leading-none">
                    {envReport.domesticIp.flag || "🌐"}
                  </span>
                  <div className="min-w-0">
                    <div className="text-[17px] font-semibold text-ink truncate">
                      {[
                        envReport.domesticIp.country,
                        envReport.domesticIp.region,
                        envReport.domesticIp.city,
                      ]
                        .filter(Boolean)
                        .filter((v, idx, arr) => arr.indexOf(v) === idx)
                        .join(" · ") || "归属地未知"}
                    </div>
                    <div className="text-[12px] text-ink-secondary truncate mt-0.5">
                      运营商：{envReport.domesticIp.isp || "未知"}
                    </div>
                  </div>
                </div>

                <div className="pt-2.5 border-t border-hairline flex items-center justify-between gap-2">
                  <span className="text-[14px] font-semibold text-ink tabular-nums select-text">
                    {envReport.domesticIp.ip}
                  </span>
                  <button
                    type="button"
                    onClick={() => void handleCopyIp(envReport.domesticIp.ip)}
                    className="inline-flex items-center gap-1 px-2.5 py-1 rounded-control bg-sidebar hover:bg-surface-hover text-[12px] text-ink transition-colors"
                  >
                    <Copy className="w-3 h-3 text-ink-secondary" />
                    复制
                  </button>
                </div>
              </>
            ) : (
              <div className="py-3 text-[13px] text-ink-secondary leading-relaxed">
                {envReport?.domesticIp.detail || "等待检测..."}
              </div>
            )}
          </div>
        </div>
        )}
      </section>

      {!onHome && <>
      {/* 2. WebRTC 泄露实时检测（精确展示每个泄露公网 IP 在哪儿） */}
      <section className="hig-card p-5 space-y-4">
        <div className="flex items-start justify-between gap-4">
          <div className="flex items-center gap-2">
            <Radio className="w-4 h-4 text-[var(--accent)]" strokeWidth={1.75} />
            <h2 className="text-[15px] font-semibold text-ink">
              WebRTC 泄露检测与公网 IP 归属
            </h2>
          </div>

          {webrtcReport && (
            <StatusPill
              tone={
                webrtcReport.status === "safe"
                  ? "green"
                  : webrtcReport.status === "leak"
                  ? "red"
                  : "amber"
              }
              dot
            >
              {webrtcReport.status === "safe"
                ? "未发现泄露"
                : webrtcReport.status === "leak"
                ? "存在公网 IP 泄露"
                : webrtcReport.status === "notice"
                ? "检测到地址暴露"
                : "已受限/不可用"}
            </StatusPill>
          )}
        </div>

        {inspecting && !webrtcReport ? (
          <div className="flex items-center gap-2 text-[13px] text-ink-secondary py-2">
            <Loader2 className="w-4 h-4 animate-spin" />
            正在通过 STUN 服务器收集 WebRTC 候选地址并反查归属地...
          </div>
        ) : webrtcReport ? (
          <div className="space-y-3.5">
            <div>
              <div className="text-[14px] font-medium text-ink">
                {webrtcReport.title}
              </div>
              <p className="text-[13px] text-ink-secondary mt-1 leading-relaxed">
                {webrtcReport.detail}
              </p>
            </div>

            {/* 逐条展示每一个 WebRTC 探测到的公网 IP 及其具体国家/省市/运营商 */}
            {webrtcReport.publicIps.length > 0 ? (
              <div className="space-y-2">
                <div className="text-[12px] font-medium text-ink-secondary">
                  WebRTC 暴露出的公网 IP 归属明细（{webrtcReport.publicIps.length}）
                </div>
                <div className="space-y-2">
                  {webrtcReport.publicIps.map((ip) => {
                    const detail = webrtcReport.publicIpDetails.find(
                      (d) => d.ip === ip
                    );
                    const isDomesticReal =
                      domesticIpStr.length > 0 && ip === domesticIpStr;
                    const isSameAsProxy =
                      effectiveIpStr.length > 0 && ip === effectiveIpStr;

                    const locationText = detail
                      ? [detail.country, detail.region, detail.city]
                          .filter(Boolean)
                          .filter((v, idx, arr) => arr.indexOf(v) === idx)
                          .join(" · ")
                      : inspecting
                      ? "正在反查位置..."
                      : "未查到归属地";

                    return (
                      <div
                        key={ip}
                        className="p-3.5 rounded-control bg-sidebar border border-hairline flex items-center justify-between gap-3 flex-wrap"
                      >
                        <div className="flex items-center gap-3 min-w-0">
                          <span className="text-[22px] leading-none">
                            {detail?.flag || "🌐"}
                          </span>
                          <div className="min-w-0">
                            <div className="flex items-center gap-2 flex-wrap">
                              <span className="text-[14px] font-semibold text-ink tabular-nums select-text">
                                {ip}
                              </span>
                              <span className="text-[13px] font-medium text-ink">
                                {locationText || detail?.detail || "公网地址"}
                              </span>
                            </div>
                            <div className="text-[12px] text-ink-secondary mt-0.5">
                              {detail?.isp
                                ? `运营商：${detail.isp}`
                                : detail?.source
                                ? `来源：${detail.source}`
                                : "已通过 STUN 反射获取"}
                            </div>
                          </div>
                        </div>

                        <div className="flex items-center gap-2 shrink-0">
                          {isDomesticReal && !isSameAsProxy && (
                            <StatusPill tone="red" dot>
                              与你国内真实宽带一致（已暴露）
                            </StatusPill>
                          )}
                          {isSameAsProxy && !isDomesticReal && (
                            <StatusPill tone="green" dot>
                              与当前代理出口一致
                            </StatusPill>
                          )}
                          {isDomesticReal && isSameAsProxy && (
                            <StatusPill tone="amber" dot>
                              当前直连宽带 IP
                            </StatusPill>
                          )}
                          {!isDomesticReal && !isSameAsProxy && (
                            <StatusPill tone="amber" dot>
                              独立公网出口
                            </StatusPill>
                          )}
                          <button
                            type="button"
                            onClick={() => void handleCopyIp(ip)}
                            className="p-1.5 rounded-control bg-surface border border-hairline hover:bg-surface-hover text-ink-secondary hover:text-ink transition-colors"
                            aria-label="复制 IP"
                          >
                            <Copy className="w-3.5 h-3.5" />
                          </button>
                        </div>
                      </div>
                    );
                  })}
                </div>
              </div>
            ) : (
              <div className="px-3.5 py-2.5 rounded-control bg-sidebar border border-hairline text-[13px] text-ink-secondary">
                未通过 WebRTC 探测到任何公网 IP 地址。
              </div>
            )}

            <div className="grid grid-cols-2 gap-2.5">
              <div className="p-3 rounded-control bg-sidebar border border-hairline">
                <div className="text-[12px] text-ink-secondary">
                  探测到的局域网内网 IP
                </div>
                <div className="text-[13px] font-medium text-ink tabular-nums mt-1 break-all">
                  {webrtcReport.localIps.length > 0
                    ? webrtcReport.localIps.join("、")
                    : "未暴露"}
                </div>
              </div>
              <div className="p-3 rounded-control bg-sidebar border border-hairline">
                <div className="text-[12px] text-ink-secondary">
                  内网地址匿名隐藏（mDNS）
                </div>
                <div className="text-[13px] font-medium text-ink mt-1">
                  {webrtcReport.mdnsProtected ? "已开启隐藏保护" : "未触发 / 常规模式"}
                </div>
              </div>
            </div>
          </div>
        ) : null}
      </section>

      {/* 3. 域名解析（DNS）出口 & 开放端口客观速览（无多余说教） */}
      {envReport && (
        <section className="grid grid-cols-2 gap-3.5">
          <div className="hig-card p-4 space-y-2.5">
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <Globe
                  className="w-4 h-4 text-ink-secondary"
                  strokeWidth={1.5}
                />
                <span className="text-[14px] font-semibold text-ink">
                  域名解析出口
                </span>
              </div>
              <StatusPill
                tone={
                  envReport.dnsLeak.status === "warning"
                    ? "amber"
                    : envReport.dnsLeak.status === "safe"
                    ? "green"
                    : "neutral"
                }
                dot
              >
                {envReport.dnsLeak.status === "warning"
                  ? "出口地区不一致"
                  : envReport.dnsLeak.status === "safe"
                  ? "正常"
                  : "未检出"}
              </StatusPill>
            </div>

            {envReport.dnsLeak.checked ? (
              <div className="space-y-1">
                <div className="text-[14px] font-medium text-ink tabular-nums">
                  {envReport.dnsLeak.resolverIp}
                </div>
                <div className="text-[12px] text-ink-secondary">
                  {envReport.dnsLeak.resolverLocation || envReport.dnsLeak.summary}
                </div>
              </div>
            ) : (
              <div className="text-[12px] text-ink-secondary">
                {envReport.dnsLeak.summary}
              </div>
            )}
          </div>

          <div className="hig-card p-4 space-y-2.5">
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <Network
                  className="w-4 h-4 text-ink-secondary"
                  strokeWidth={1.5}
                />
                <span className="text-[14px] font-semibold text-ink">
                  本机开放监听端口
                </span>
              </div>
              <span className="text-[12px] text-ink-secondary">
                可在左侧「流量明细」查看详情
              </span>
            </div>

            <div className="flex items-baseline gap-4 tabular-nums">
              <div>
                <span className="text-[18px] font-semibold text-ink">
                  {envReport.totalPortCount}
                </span>
                <span className="text-[12px] text-ink-secondary ml-1">
                  个监听
                </span>
              </div>
              <div className="text-[12px] text-ink-secondary">
                对外开放 {envReport.exposedPortCount} · 正在使用{" "}
                {envReport.inUsePortCount}
              </div>
            </div>
          </div>
        </section>
      )}
      </>}
    </div>
  );
}
