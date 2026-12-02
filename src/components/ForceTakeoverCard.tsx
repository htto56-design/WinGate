import { useEffect, useState } from "react";
import { AlertTriangle, Loader2, Power, RefreshCw, Shield } from "lucide-react";

import { useAppStore } from "../stores/useAppStore";
import { FamilyRoutes } from "./FamilyRoutes";
import { StatusPill } from "./StatusPill";

export function ForceTakeoverCard() {
  const ft = useAppStore((s) => s.forceTakeover);
  const directMode = useAppStore((s) => s.gateway.directMode);
  const subCount = useAppStore((s) => s.subscriptions.length);
  const activeSubName = useAppStore(
    (s) => s.subscriptions.find((sub) => sub.isActive)?.name || ""
  );
  const toggling = useAppStore((s) => s.loading.togglingTakeover);
  const toggleForceTakeover = useAppStore((s) => s.toggleForceTakeover);
  const refreshForceTakeover = useAppStore((s) => s.refreshForceTakeover);

  const [targetKind, setTargetKind] = useState<"external_port" | "app_groups" | "wingate_sub">(
    ft.targetKind === "wingate_sub" && subCount > 0
      ? "wingate_sub"
      : ft.targetKind === "app_groups" ? "app_groups" : "external_port"
  );
  const [portInput, setPortInput] = useState(String(ft.targetPort || 10808));

  useEffect(() => {
    if (ft.targetPort > 0) {
      setPortInput(String(ft.targetPort));
    }
  }, [ft.targetPort]);

  useEffect(() => {
    if (ft.targetKind === "wingate_sub" && subCount > 0) {
      setTargetKind("wingate_sub");
    } else if (ft.targetKind === "app_groups") {
      setTargetKind("app_groups");
    } else if (ft.targetKind === "external_port") {
      setTargetKind("external_port");
    }
  }, [ft.targetKind, subCount]);

  const grouped = targetKind === "app_groups";
  const usesPort = targetKind !== "wingate_sub";
  const conflictBlocks = targetKind !== "external_port" && Boolean(ft.conflictAdapter);
  const parsedPort = Number(portInput);
  const invalidPort = usesPort && (!Number.isInteger(parsedPort) || parsedPort < 1024 || parsedPort > 65535);
  const handleToggle = async () => {
    if (ft.enabled) {
      await toggleForceTakeover({ enabled: false });
      return;
    }
    if (invalidPort) return;
    await toggleForceTakeover({
      enabled: true,
      targetKind,
      targetPort: usesPort ? parsedPort : undefined,
      targetProtocol: "auto",
    });
  };

  return (
    <section
      className={`hig-card p-4 flex flex-col justify-between gap-3 h-full transition-colors ${
        ft.enabled
          ? "border-[var(--status-green)]/55 bg-[var(--status-green-soft)]/18"
          : ""
      }`}
    >
      <div className="space-y-3">
        {/* 头部：标题 + 状态 + 唯一一键开关 */}
        <div className="flex items-start justify-between gap-3">
          <div className="flex items-center gap-2.5 min-w-0">
            <div
              className={`w-9 h-9 rounded-control flex items-center justify-center shrink-0 ${
                ft.enabled
                  ? "bg-[var(--status-green-soft)] text-[var(--status-green)]"
                  : "bg-[var(--accent-soft)] text-[var(--accent)]"
              }`}
            >
              <Shield className="w-[18px] h-[18px]" strokeWidth={1.75} />
            </div>
            <div className="min-w-0">
              <div className="flex items-center gap-2 flex-wrap">
                <h2 className="text-[15px] font-semibold text-ink">
                  电脑代理
                </h2>
                {ft.enabled ? (
                  <StatusPill tone="green" dot>
                    已开启
                  </StatusPill>
                ) : (
                  <StatusPill tone="neutral" dot>
                    未开启
                  </StatusPill>
                )}
              </div>
              <p className="text-[12px] text-ink-secondary mt-0.5">
                {ft.enabled
                  ? (grouped ? "整组软件按下方选择上网。关闭分组可恢复之前的设置。" : "WinGate 正在管理电脑连接。点击「关闭代理」即可停止。")
                  : "先选择代理来源，再点击开启。列在「直连软件」中的应用仍使用本地网络。"}
              </p>
            </div>
          </div>

          <button
            type="button"
            disabled={toggling || (!ft.enabled && (invalidPort || conflictBlocks || directMode))}
            title={
              !ft.enabled && conflictBlocks
                ? "其他软件正在接管网络，请先在原软件里关闭它的接管模式"
                : undefined
            }
            onClick={() => void handleToggle()}
            className={`shrink-0 h-[34px] px-3.5 rounded-pill text-[13px] font-medium inline-flex items-center gap-1.5 transition-all cursor-pointer disabled:opacity-60 ${
              ft.enabled
                ? "bg-[var(--status-red)] hover:brightness-95 text-white shadow-[0_2px_8px_rgba(255,59,48,0.22)]"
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
                ? grouped ? "关闭分组" : "关闭代理"
                : directMode ? "先关闭一键直连"
                : conflictBlocks
                ? "请先关原接管"
                : grouped ? "开启分组" : "开启代理"}
            </span>
          </button>
        </div>

        {/* 若其他软件正在开启虚拟接管网卡，温和说明如何切换 */}
        {!ft.enabled && ft.conflictAdapter && (
          <div className="rounded-control bg-[var(--status-amber-soft)] border border-[var(--status-amber)]/35 px-3 py-2 flex items-center justify-between gap-2">
            <div className="flex items-start gap-2 min-w-0">
              <AlertTriangle
                className="w-3.5 h-3.5 text-[var(--status-amber)] shrink-0 mt-0.5"
                strokeWidth={1.75}
              />
              <span className="text-[12px] text-ink leading-snug">
                {conflictBlocks ? "请先关闭 v2rayN 或其他代理软件的 TUN，保留本机代理端口。" : "检测到 " + ft.conflictAdapter + "。开启后，Edge 等使用 Windows 代理的软件由 WinGate 分流；其他流量继续由原软件管理。"}
              </span>
            </div>
            <button
              type="button"
              onClick={() => void refreshForceTakeover()}
              className="shrink-0 p-1 rounded-[6px] bg-surface border border-hairline hover:bg-surface-hover text-ink"
              title="重新检测"
            >
              <RefreshCw className="w-3.5 h-3.5" />
            </button>
          </div>
        )}

        {/* 主体配置区：开启时显示状态，未开启时仅保留最直观的代理端口 */}
        {ft.enabled ? (
          <div className="rounded-control bg-surface/85 border border-[var(--status-green)]/30 px-3 py-2.5 text-[12px] text-ink space-y-1">
            <div className="font-medium">{ft.targetLabel}</div>
            <div className="text-ink-secondary">
              直连网卡：{ft.physicalInterface || "默认网卡"}
            </div>
          </div>
        ) : (
          <div className="space-y-2.5">
            <div role="group" aria-label="代理方式" className="flex flex-wrap gap-1">
              {([["external_port", "整机代理"], ["app_groups", "按软件组分流"], ["wingate_sub", "订阅线路"]] as const)
                .filter(([id]) => id !== "wingate_sub" || subCount > 0)
                .map(([id, label]) => <button type="button" key={id} aria-pressed={targetKind === id}
                  onClick={() => setTargetKind(id)} className={"px-3 py-1.5 rounded-control text-xs " +
                    (targetKind === id ? "bg-[var(--accent)] text-white" : "bg-sidebar text-ink-secondary")}>{label}</button>)}
            </div>
            {grouped && <p className="text-xs text-ink-secondary">保留 v2rayN 的本机端口，关闭它的 TUN。WinGate 会启用自己的虚拟网卡，接收软件直接发出的连接。</p>}
            {usesPort ? (
              <div className="flex items-center gap-2 flex-wrap">
                <span className="text-[12px] text-ink-secondary">
                  代理软件显示的端口号
                </span>
                <div className="inline-flex items-center rounded-control border border-hairline bg-canvas overflow-hidden">
                  <span className="px-2 py-1 text-[12px] text-ink-secondary bg-sidebar border-r border-hairline tabular-nums">
                    127.0.0.1 :
                  </span>
                  <input
                    aria-label="代理软件的端口号"
                    aria-invalid={invalidPort}
                    aria-describedby="port-hint"
                    type="number"
                    min={1024}
                    max={65535}
                    value={portInput}
                    onChange={(e) => setPortInput(e.target.value)}
                    className="w-[74px] px-2 py-1 bg-transparent text-[13px] font-medium text-ink tabular-nums focus:outline-none"
                    placeholder="10808"
                  />
                </div>
                <button
                  type="button"
                  onClick={() => void refreshForceTakeover()}
                  aria-label="重新检测本机代理端口"
                  title="重新检测本机代理端口"
                  className="p-1.5 rounded-control border border-hairline bg-sidebar hover:bg-surface-hover text-ink-secondary hover:text-ink transition-colors"
                >
                  <RefreshCw className="w-3.5 h-3.5" strokeWidth={1.5} />
                </button>
                <small id="port-hint" className="basis-full text-ink-secondary">{invalidPort ? "请输入 1024 到 65535 之间的整数。" : "在代理软件的设置里找「本地端口」，把对应数字填在这里。"}</small>
              </div>
            ) : (
              <div className="text-[12px] text-ink-secondary bg-sidebar px-3 py-2 rounded-control border border-hairline">
                开启后将统一走订阅「{activeSubName || "当前订阅"}」的选定线路
              </div>
            )}
          </div>
        )}
      </div>

      {grouped && <FamilyRoutes active={ft.enabled && ft.targetKind === "app_groups"} disabled={toggling} />}

      {/* 底部快捷识别的代理端口 */}
      <div className="pt-2.5 border-t border-hairline flex items-center justify-between gap-2 flex-wrap">
        {!ft.enabled &&
        usesPort &&
        ft.detectedPorts.length > 0 ? (
          <div className="flex items-center gap-1.5 flex-wrap min-w-0">
            <span className="text-[11px] text-ink-secondary">已发现端口：</span>
            {ft.detectedPorts.slice(0, 2).map((dp) => (
              <button
                key={dp.port}
                type="button"
                onClick={() => setPortInput(String(dp.port))}
                className={`px-2 py-0.5 rounded-pill text-[11px] border tabular-nums transition-colors ${
                  portInput === String(dp.port)
                    ? "bg-[var(--accent)] text-white border-[var(--accent)]"
                    : "bg-sidebar text-ink border-hairline hover:border-[var(--accent)]"
                }`}
              >
                {dp.port} · {dp.displayName}
              </button>
            ))}
          </div>
        ) : (
          <span className="text-[11px] text-ink-secondary truncate">
            {ft.physicalInterface
              ? `当前网卡：${ft.physicalInterface}`
              : "自动识别本机上网网卡"}
          </span>
        )}
      </div>
    </section>
  );
}
