import { useEffect, useState } from "react";
import { AlertTriangle, Globe2, Loader2, Power, RefreshCw, Shield } from "lucide-react";

import { useAppStore } from "../stores/useAppStore";
import { formatSpeed } from "../utils/format";
import { FamilyRoutes } from "./FamilyRoutes";
import { StatusPill } from "./StatusPill";

export function ForceTakeoverCard() {
  const ft = useAppStore((s) => s.forceTakeover);
  const telemetry = useAppStore((s) => s.telemetry);
  const directMode = useAppStore((s) => s.gateway.directMode);
  const navigate = useAppStore((s) => s.setNavTab);
  const activeSubName = useAppStore(
    (s) => s.subscriptions.find((sub) => sub.isActive)?.name || ""
  );
  const toggling = useAppStore((s) => s.loading.togglingTakeover);
  const toggleForceTakeover = useAppStore((s) => s.toggleForceTakeover);
  const applyProxyRoutes = useAppStore((s) => s.applyProxyRoutes);
  const refreshForceTakeover = useAppStore((s) => s.refreshForceTakeover);

  const [targetKind, setTargetKind] = useState<"app_groups" | "external_port" | "wingate_sub">(
    ft.targetKind === "wingate_sub"
      ? "wingate_sub"
      : ft.targetKind === "external_port"
      ? "external_port"
      : "app_groups"
  );
  const [portInput, setPortInput] = useState(String(ft.targetPort || 10808));

  useEffect(() => {
    if (ft.targetPort > 0) {
      setPortInput(String(ft.targetPort));
    }
  }, [ft.targetPort]);

  useEffect(() => {
    if (ft.targetKind === "wingate_sub") {
      setTargetKind("wingate_sub");
    } else if (ft.targetKind === "external_port") {
      setTargetKind("external_port");
    } else if (ft.targetKind === "app_groups") {
      setTargetKind("app_groups");
    }
  }, [ft.targetKind]);

  const grouped = targetKind === "app_groups";
  const usesPort = targetKind !== "wingate_sub";
  const conflictOwner =
    ft.conflictAdapterOwner ||
    telemetry.conflictTunOwner ||
    ft.conflictAdapter ||
    telemetry.conflictTunName ||
    null;
  const conflictBlocks = targetKind === "wingate_sub" && Boolean(conflictOwner);
  const parsedPort = Number(portInput);
  const invalidPort =
    usesPort && (!Number.isInteger(parsedPort) || parsedPort < 1024 || parsedPort > 65535);
  const wingateTunActive = Boolean(ft.wingateTunActive || telemetry.wingateTunActive);
  const proxyApps = telemetry.proxyApps ?? [];

  const handleToggle = async () => {
    if (ft.enabled) {
      await toggleForceTakeover({ enabled: false });
      return;
    }
    if (invalidPort) return;
    if (targetKind === "app_groups") {
      await applyProxyRoutes(parsedPort);
      return;
    }
    await toggleForceTakeover({
      enabled: true,
      targetKind,
      targetPort: usesPort ? parsedPort : undefined,
      targetProtocol: "auto",
    });
  };

  return (
    <section
      className={`hig-card p-3.5 flex flex-col justify-between gap-2.5 transition-colors ${
        ft.enabled
          ? "border-[var(--status-green)]/55 bg-[var(--status-green-soft)]/14"
          : ""
      }`}
    >
      <div className="space-y-2">
        {/* 头部：标题 + 状态 + 唯一主控开关 */}
        <div className="flex items-start justify-between gap-2">
          <div className="flex items-center gap-2 min-w-0">
            <div
              className={`w-8 h-8 rounded-control flex items-center justify-center shrink-0 ${
                ft.enabled
                  ? "bg-[var(--status-green-soft)] text-[var(--status-green)]"
                  : "bg-[var(--accent-soft)] text-[var(--accent)]"
              }`}
            >
              <Shield className="w-4 h-4" strokeWidth={1.75} />
            </div>
            <div className="min-w-0">
              <div className="flex items-center gap-1.5 flex-wrap">
                <h2 className="text-[15px] font-semibold text-ink">
                  指定软件强制走代理
                </h2>
                {ft.enabled ? (
                  <StatusPill tone="green" dot>
                    {wingateTunActive ? "WinGate 虚拟网卡运行中" : "已开启"}
                  </StatusPill>
                ) : (
                  <StatusPill tone="neutral" dot>
                    未开启
                  </StatusPill>
                )}
              </div>
              <p className="text-[11.5px] text-ink-secondary mt-0.5 leading-snug">
                {ft.enabled
                  ? grouped
                    ? "WinGate 自建虚拟网卡按下列名单转发，其余走本地宽带。"
                    : "WinGate 正在代理电脑连接，点「关闭代理」恢复。"
                  : !usesPort
                  ? "WinGate 使用自己的虚拟网卡和已导入的节点，可以单独运行。"
                  : "关闭 v2rayN 的 TUN（保留端口）后，仍强制下列软件走代理。"}
              </p>
            </div>
          </div>

          <button
            type="button"
            disabled={toggling || (!ft.enabled && (invalidPort || conflictBlocks || directMode || (!usesPort && !activeSubName)))}
            onClick={() => void handleToggle()}
            className={`shrink-0 h-[31px] px-3 rounded-pill text-[12px] font-medium inline-flex items-center gap-1.5 transition-all cursor-pointer disabled:opacity-60 ${
              ft.enabled
                ? "bg-[var(--status-red)] hover:brightness-95 text-white shadow-[0_2px_8px_rgba(255,59,48,0.2)]"
                : "bg-[var(--accent)] hover:bg-[var(--accent-hover)] text-white shadow-[0_2px_8px_rgba(0,113,227,0.2)]"
            }`}
          >
            {toggling ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin" />
            ) : (
              <Power className="w-3.5 h-3.5" strokeWidth={1.85} />
            )}
            <span>
              {toggling
                ? ft.enabled
                  ? "关闭中..."
                  : "开启中..."
                : ft.enabled
                ? "关闭代理"
                : directMode
                ? "先关一键直连"
                : grouped
                ? "开启强制代理"
                : !usesPort ? "开启独立代理" : "开启整机代理"}
            </span>
          </button>
        </div>

        {/* 若 v2rayN 等其他软件仍开着 TUN，明确区分两者的虚拟网卡 */}
        {!ft.enabled && conflictOwner && (
          <div className="rounded-control bg-[var(--status-amber-soft)] border border-[var(--status-amber)]/35 px-2.5 py-1.5 flex items-center justify-between gap-2">
            <div className="flex items-start gap-1.5 min-w-0">
              <AlertTriangle
                className="w-3.5 h-3.5 text-[var(--status-amber)] shrink-0 mt-0.5"
                strokeWidth={1.75}
              />
              <span className="text-[11px] text-ink leading-snug">
                <strong>{conflictOwner}</strong> 开启中。{usesPort ? `使用外部端口分流时，请先关闭原软件 TUN，保留 ${portInput || "10808"} 端口。` : "开启独立代理前，请先关闭原软件 TUN，也可以直接退出原软件。"}
              </span>
            </div>
            <button
              type="button"
              onClick={() => void refreshForceTakeover()}
              className="shrink-0 p-1 rounded-[6px] bg-surface border border-hairline hover:bg-surface-hover text-ink"
              title="重新检测虚拟网卡状态"
            >
              <RefreshCw className="w-3 h-3" />
            </button>
          </div>
        )}

        {/* 运行状态 / 端口选择 */}
        {ft.enabled ? (
          <div className="rounded-control bg-surface/85 border border-[var(--status-green)]/30 px-2.5 py-1.5 text-[11.5px] text-ink flex items-center justify-between gap-2 flex-wrap">
            <span className="font-medium">
              {wingateTunActive
                ? ft.targetKind === "wingate_sub" ? `WinGateTakeover 网卡 · 独立代理 · ${activeSubName || "当前线路"}` : `WinGateTakeover 网卡 · 转发至 127.0.0.1:${ft.targetPort}`
                : ft.targetLabel}
            </span>
            <span className="text-ink-secondary">
              直连网卡：{ft.physicalInterface || "默认网卡"}
            </span>
          </div>
        ) : (
          <div className="space-y-1.5">
            <div className="flex items-center justify-between gap-2 flex-wrap">
              <div role="group" aria-label="代理方式" className="inline-flex gap-1 bg-sidebar p-0.5 rounded-control border border-hairline/70">
                {(
                  [
                    ["app_groups", "软件组分流"],
                    ["external_port", "整机代理"],
                    ["wingate_sub", "独立代理"],
                  ] as const
                )
                  .map(([id, label]) => (
                    <button
                      type="button"
                      key={id}
                      aria-pressed={targetKind === id}
                      onClick={() => setTargetKind(id)}
                      className={`px-2 py-1 rounded-[6px] text-[11.5px] font-medium transition-colors ${
                        targetKind === id
                          ? "bg-[var(--accent)] text-white"
                          : "text-ink-secondary hover:text-ink"
                      }`}
                    >
                      {label}
                    </button>
                  ))}
              </div>

              {usesPort && (
                <div className="flex items-center gap-1.5 flex-wrap">
                  <span className="text-[11px] text-ink-secondary">端口</span>
                  <div className="inline-flex items-center rounded-control border border-hairline bg-canvas overflow-hidden">
                    <span className="px-1.5 py-0.5 text-[11px] text-ink-secondary bg-sidebar border-r border-hairline tabular-nums">
                      127.0.0.1:
                    </span>
                    <input
                      aria-label="代理软件的端口号"
                      aria-invalid={invalidPort}
                      type="number"
                      min={1024}
                      max={65535}
                      value={portInput}
                      onChange={(e) => setPortInput(e.target.value)}
                      className="w-[58px] px-1.5 py-0.5 bg-transparent text-[11.5px] font-medium text-ink tabular-nums focus:outline-none"
                      placeholder="10808"
                    />
                  </div>
                  <button
                    type="button"
                    onClick={() => void refreshForceTakeover()}
                    aria-label="重新检测本机代理端口"
                    title="重新检测本机代理端口"
                    className="p-1 rounded-control border border-hairline bg-sidebar hover:bg-surface-hover text-ink-secondary hover:text-ink transition-colors"
                  >
                    <RefreshCw className="w-3 h-3" strokeWidth={1.6} />
                  </button>
                </div>
              )}
            </div>

            {usesPort && ft.detectedPorts.length > 0 && (
              <div className="flex items-center gap-1.5 flex-wrap">
                <span className="text-[11px] text-ink-secondary">识别来源：</span>
                {ft.detectedPorts.slice(0, 3).map((dp) => (
                  <button
                    key={dp.port}
                    type="button"
                    onClick={() => setPortInput(String(dp.port))}
                    className={`px-2 py-0.5 rounded-pill text-[10.5px] border tabular-nums transition-colors ${
                      portInput === String(dp.port)
                        ? "bg-[var(--accent)] text-white border-[var(--accent)]"
                        : "bg-sidebar text-ink border-hairline hover:border-[var(--accent)]"
                    }`}
                  >
                    {dp.port} · {dp.displayName}
                  </button>
                ))}
              </div>
            )}

            {targetKind === "wingate_sub" && (
              <div className="text-[11.5px] text-ink-secondary bg-sidebar px-3 py-1.5 rounded-control border border-hairline">
                {activeSubName ? `使用「${activeSubName}」的选定节点，直连名单仍走本地宽带。` : (
                  <button type="button" className="text-[var(--accent)] underline" onClick={() => navigate("subscriptions")}>
                    去「我的线路」导入节点
                  </button>
                )}
              </div>
            )}
          </div>
        )}

        {/* 实时正在走代理的软件（约 3 行高度，可平滑滚动查看） */}
        <div className="rounded-control bg-sidebar/75 border border-hairline/80 px-2.5 py-1.5 space-y-1">
          <div className="flex items-center justify-between text-[11px]">
            <span className="inline-flex items-center gap-1 font-medium text-ink">
              <Globe2 className="w-3 h-3 text-[var(--accent)]" />
              正在走代理的软件（{proxyApps.length}）
            </span>
            {proxyApps.length > 3 && (
              <span className="text-[10.5px] text-ink-secondary">可上下滑动查看全部</span>
            )}
          </div>
          <div className="max-h-[92px] overflow-y-auto overscroll-contain divide-y divide-hairline/60 pr-1">
            {proxyApps.length === 0 ? (
              <div className="py-1 text-[11px] text-ink-secondary">
                当前暂无活跃软件连接代理通道
              </div>
            ) : (
              proxyApps.map((app) => {
                const totalBps = app.downBps + app.upBps;
                return (
                  <div
                    key={app.name}
                    className="h-[28px] flex items-center justify-between gap-2 text-[11.5px]"
                  >
                    <div className="min-w-0 flex items-center gap-1.5">
                      <span className="w-1.5 h-1.5 rounded-full bg-[var(--accent)] shrink-0" />
                      <span className="font-medium text-ink truncate">{app.displayName}</span>
                      <span className="text-[10.5px] text-ink-secondary truncate hidden sm:inline">
                        {app.viaLabel}
                      </span>
                    </div>
                    <div className="shrink-0 flex items-center gap-1.5 tabular-nums">
                      {totalBps > 0 && (
                        <span className="text-[11px] text-ink font-medium">
                          {formatSpeed(totalBps)}
                        </span>
                      )}
                      <StatusPill tone="blue" className="text-[10.5px] px-1.5 py-0.5">
                        {app.connections} 连接
                      </StatusPill>
                    </div>
                  </div>
                );
              })
            )}
          </div>
        </div>
      </div>

      {(ft.enabled ? ft.targetKind !== "external_port" : targetKind !== "external_port") && (
        <FamilyRoutes
          active={ft.enabled && wingateTunActive}
          disabled={toggling || directMode}
        />
      )}
    </section>
  );
}
