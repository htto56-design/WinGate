import { useState } from "react";
import { Globe2, Laptop, Route } from "lucide-react";
import { ToggleSwitch } from "../components/ToggleSwitch";
import { isTauriRuntime } from "../api/tauri";
import { ForceTakeoverCard } from "../components/ForceTakeoverCard";
import { DirectWhitelistCard } from "../components/DirectWhitelistCard";
import { NetworkAuditPage } from "./NetworkAuditPage";
import { MetricStrip } from "../components/MetricStrip";
import { SpeedChart } from "../components/SpeedChart";
import { TrafficSplitBoard } from "../components/TrafficSplitBoard";
import { useAppStore } from "../stores/useAppStore";

/** 独立订阅实时网速、代理/直连分流看板与曲线，避免遥测刷新带动上方开关重渲染 */
function HomeSpeedSection() {
  const telemetry = useAppStore((s) => s.telemetry);
  const gatewayEnabled = useAppStore((s) => s.gateway.enabled);

  return (
    <>
      <MetricStrip
        downBps={telemetry.downBps}
        upBps={telemetry.upBps}
        activeProcessCount={telemetry.topProcesses.length}
        activeConnections={telemetry.activeConnections}
        todayTotalBytes={telemetry.todayTotalBytes}
        todayDownBytes={telemetry.todayDownBytes}
        todayUpBytes={telemetry.todayUpBytes}
        monitoringLocal={telemetry.monitoringLocal}
      />

      <TrafficSplitBoard
        proxyBps={telemetry.proxyBps}
        directBps={telemetry.directBps}
        proxyDownBps={telemetry.proxyDownBps}
        proxyUpBps={telemetry.proxyUpBps}
        directDownBps={telemetry.directDownBps}
        directUpBps={telemetry.directUpBps}
        proxyApps={telemetry.proxyApps}
        directApps={telemetry.directApps}
        activeAdapterName={telemetry.activeAdapterName}
      />

      <SpeedChart
        history={telemetry.history}
        gatewayEnabled={gatewayEnabled}
        proxyBps={telemetry.proxyBps}
        directBps={telemetry.directBps}
        downBps={telemetry.downBps}
        upBps={telemetry.upBps}
      />
    </>
  );
}

export function HomePage() {
  const status = useAppStore((s) => s.gateway.status);
  const recoveryNotice = useAppStore(s => s.gateway.recoveryNotice);
  const enabled = useAppStore((s) => s.gateway.enabled);
  const activeNodeName = useAppStore((s) => s.gateway.activeNodeName);
  const subscriptions = useAppStore((s) => s.subscriptions);
  const forceTakeover = useAppStore((s) => s.forceTakeover);
  const telemetry = useAppStore((s) => s.telemetry);
  const takeover = forceTakeover.enabled;
  const loading = useAppStore((s) => s.loading.bootstrapping);
  const [restoreFailed, setRestoreFailed] = useState(false);
  const direct = useAppStore((s) => s.gateway.directMode);
  const togglingHomeTun = useAppStore((s) => s.loading.togglingHomeTun);
  const busy = useAppStore(
    (s) =>
      s.loading.togglingDirect ||
      s.loading.togglingGateway ||
      s.loading.togglingTakeover ||
      s.loading.togglingHomeTun ||
      s.loading.switchingMode
  );
  const toggleDirect = useAppStore((s) => s.toggleDirect);
  const setHomeTun = useAppStore((s) => s.setHomeTun);
  const tunOn = takeover && forceTakeover.targetKind === "wingate_sub";
  const externalTakeoverBlocked = takeover && forceTakeover.targetKind !== "wingate_sub";
  const hasActiveSub = subscriptions.some((s) => s.isActive);

  const detectedFirst = forceTakeover.detectedPorts[0];
  const standalone = enabled && (!takeover || forceTakeover.targetKind === "wingate_sub");
  const upstreamLabel = standalone ? `WinGate · ${activeNodeName || "我的线路"}` :
    telemetry.upstreamProxyLabel ||
    (detectedFirst ? `${detectedFirst.displayName}（127.0.0.1:${detectedFirst.port}）` : "");
  const extTunName = telemetry.conflictTunName || forceTakeover.conflictAdapter;
  const extTunOwner =
    telemetry.conflictTunOwner ||
    forceTakeover.conflictAdapterOwner ||
    (extTunName ? `外部虚拟网卡（${extTunName}）` : null);
  const wingateTunActive = Boolean(telemetry.wingateTunActive || forceTakeover.wingateTunActive);
  const expectsTun = takeover && forceTakeover.targetKind !== "external_port";
  const tunLabel = wingateTunActive ? "WinGateTakeover · 运行中" : expectsTun ? "未检测到网卡" : takeover ? "系统代理分流" : "未开启";

  const headline = loading
    ? "正在读取当前网络状态…"
    : direct
    ? "已开启一键直连（当前走本地宽带）"
    : status === "error"
    ? "代理连接异常"
    : status === "starting"
    ? "正在切换网络分流…"
    : standalone && wingateTunActive
    ? "WinGate 独立代理已开启"
    : wingateTunActive
    ? "WinGate 自建虚拟网卡正在按软件分流"
    : expectsTun
    ? "尚未检测到 WinGate 虚拟网卡"
    : extTunOwner && takeover
    ? `${extTunOwner} 与 WinGate 系统分流协作中`
    : extTunOwner
    ? `${extTunOwner} 正在接管整机流量`
    : takeover
    ? "WinGate 正在通过系统代理分流"
    : enabled
    ? `正在使用订阅代理（${activeNodeName || "默认线路"}）`
    : upstreamLabel
    ? "原虚拟网卡已关闭，当前默认走本地宽带"
    : "未开启代理，全部流量走本地宽带";

  const explanation = loading
    ? "正在探测本机代理端口、虚拟网卡和默认出口…"
    : direct
    ? extTunOwner
      ? `已关闭系统代理；注意 ${extTunOwner} 仍在运行，如需彻底停用请在原软件关闭 TUN。`
      : "WinGate 代理和 Windows 系统代理均已关闭，所有软件正直接通过本地宽带联网。"
    : standalone && wingateTunActive
    ? `当前节点为「${activeNodeName || "我的线路"}」。直连名单走本地宽带，其余公网流量通过 WinGate 的节点联网。`
    : expectsTun && !wingateTunActive
    ? "请查看代理状态或诊断日志，确认虚拟网卡已成功启动。"
    : wingateTunActive && forceTakeover.targetKind === "app_groups"
    ? `WinGate 已自建虚拟网卡（WinGateTakeover）：左侧勾选走代理的软件（含 ChatGPT/Codex、Chrome、Antigravity 等后台组件）正强制经 ${upstreamLabel || `端口 ${forceTakeover.targetPort}`} 联网，其余走本地宽带。`
    : wingateTunActive
    ? `整机流量由 WinGate 虚拟网卡接管，代理来源为 ${upstreamLabel || forceTakeover.targetLabel}。`
    : extTunOwner
    ? takeover
      ? `遵循系统代理的软件已由 WinGate 按名单分流；忽略系统代理的软件当前仍经过 ${extTunOwner}。`
      : `当前无需额外操作，软件正经过 ${extTunOwner} 走代理；如需关闭原 TUN 后改由 WinGate 接管指定软件，请先在原软件关 TUN，再点下方「开启强制代理」。`
    : takeover
    ? `WinGate 正在监听分流，但未开启自建虚拟网卡，不认 Windows 系统代理的软件会直连宽带；切到「软件组分流」点击开启即可强制接管。`
    : enabled
    ? "当前使用内置订阅线路分流，可在右侧「我的线路」切换地区。"
    : upstreamLabel
    ? `已检测到 ${upstreamLabel} 在后台待命；点击左侧「开启强制代理」，WinGate 将自建虚拟网卡让选定软件在无外部 TUN 时依旧强制走代理。`
    : "可选择「独立代理」使用已导入的节点，或启动 v2rayN 后通过本机端口分流。";

  return (
    <div className="overview-stack">
      <section className="route-hero">
        <div className="route-hero-top">
          <div className="route-copy min-w-0 flex-1">
            <span className="route-label"><Route size={14} /> 当前网络状态</span>
            <h2>{headline}</h2>
            <p className="text-[12px] text-[#d3ede5] leading-snug">{explanation}</p>
            {recoveryNotice && <p role="status" className="mt-1.5 text-xs text-[#fde68a]">{recoveryNotice}</p>}
          </div>
          <div className="route-map shrink-0" aria-hidden="true">
            <span><Laptop size={20} />电脑</span><i />
            <span><Route size={20} />{loading ? "读取中" : wingateTunActive ? "WinGate 网卡" : extTunOwner ? "原软件 TUN" : takeover || enabled ? "WinGate" : "本地宽带"}</span><i />
            <span><Globe2 size={20} />互联网</span>
          </div>
        </div>
        <div className="grid grid-cols-3 gap-2 text-[11px]">
          <div
            title={`代理来源：${upstreamLabel || "未检测到"}`}
            className="min-w-0 flex items-center gap-1.5 px-2.5 py-1.5 rounded-[8px] bg-white/10 border border-white/18 text-white"
          >
            <span className={`w-1.5 h-1.5 rounded-full shrink-0 ${upstreamLabel ? "bg-[#4ade80]" : "bg-white/45"}`} />
            <span className="text-white/75 shrink-0">代理来源</span>
            <span className="font-medium truncate">{upstreamLabel || "未检测到"}</span>
          </div>
          <div
            title={`外部虚拟网卡：${extTunOwner ? `${extTunOwner} · 已开启` : "未开启（原 TUN 已关）"}`}
            className="min-w-0 flex items-center gap-1.5 px-2.5 py-1.5 rounded-[8px] bg-white/10 border border-white/18 text-white"
          >
            <span className={`w-1.5 h-1.5 rounded-full shrink-0 ${extTunOwner ? "bg-[#fbbf24]" : "bg-white/45"}`} />
            <span className="text-white/75 shrink-0">外部虚拟网卡</span>
            <span className="font-medium truncate">{extTunOwner ? `${extTunOwner} · 已开启` : "未开启"}</span>
          </div>
          <div
            title={`WinGate 虚拟网卡：${tunLabel}`}
            className="min-w-0 flex items-center gap-1.5 px-2.5 py-1.5 rounded-[8px] bg-white/10 border border-white/18 text-white"
          >
            <span className={`w-1.5 h-1.5 rounded-full shrink-0 ${wingateTunActive ? "bg-[#4ade80]" : takeover ? "bg-[#38bdf8]" : "bg-white/45"}`} />
            <span className="text-white/75 shrink-0">WinGate 虚拟网卡</span>
            <span className="font-medium truncate">{tunLabel}</span>
          </div>
        </div>
      </section>
      <NetworkAuditPage onHome />
      <div className="grid grid-cols-1 min-[1080px]:grid-cols-2 gap-3">
        <section className="hig-card px-4 py-2.5 flex items-center justify-between gap-4">
          <div className="min-w-0">
            <div className="flex items-center gap-2 flex-wrap">
              <h2 className="text-[14px] font-semibold">独立 TUN 模式</h2>
              {activeNodeName && (
                <span className="text-[11px] px-1.5 py-0.5 rounded bg-surface border border-hairline text-ink-secondary truncate max-w-[180px]">
                  {activeNodeName}
                </span>
              )}
            </div>
            <p className="text-[12px] text-ink-secondary mt-0.5">
              {direct
                ? "已开启一键直连，请先关闭后再启用独立 TUN。"
                : externalTakeoverBlocked
                ? "正在使用外部端口 / 软件组分流（若仅为直连名单借用，开启本开关将自动平滑切换）。"
                : extTunOwner
                ? `检测到 ${extTunOwner} 正在运行，开启前需先关闭原软件 TUN。`
                : !hasActiveSub
                ? "请先在「我的线路」启用订阅；测速仅使用隔离内核，不会切换此开关。"
                : "直接用「我的线路」接管整机流量；节点测速与切换不会误开本开关。"}
            </p>
          </div>
          <div className="flex items-center gap-2 shrink-0">
            <span className="text-xs text-ink-secondary">
              {togglingHomeTun ? "切换中…" : tunOn ? "已开启" : "已关闭"}
            </span>
            <ToggleSwitch
              checked={tunOn}
              onChange={(next) => void setHomeTun(next)}
              disabled={loading || busy || direct || !isTauriRuntime()}
              ariaLabel="独立 TUN 模式"
            />
          </div>
        </section>

        <section className="hig-card px-4 py-2.5 flex items-center justify-between gap-4">
          <div className="min-w-0">
            <div className="flex items-center gap-2 flex-wrap">
              <h2 className="text-[14px] font-semibold">一键直连</h2>
              <span className="text-[12px] text-ink-secondary">
                停止 WinGate 并关闭 Windows 系统代理；独立 TUN 或软件内代理需在对应软件中关闭。
              </span>
            </div>
            {direct && restoreFailed && (
              <button
                type="button"
                disabled={busy}
                className="block mt-1 text-xs text-accent underline"
                onClick={() => void toggleDirect(false, false)}
              >
                放弃恢复原线路，保持当前网络
              </button>
            )}
          </div>
          <div className="flex items-center gap-2 shrink-0">
            <span className="text-xs text-ink-secondary">
              {busy ? "切换中…" : direct ? "已开启" : "已关闭"}
            </span>
            <ToggleSwitch
              checked={direct}
              onChange={async (next) => setRestoreFailed(!(await toggleDirect(next)) && !next)}
              disabled={loading || busy || !isTauriRuntime()}
              ariaLabel="一键直连"
            />
          </div>
        </section>
      </div>
      <div className="grid grid-cols-1 min-[1080px]:grid-cols-2 gap-3 items-start">
        <ForceTakeoverCard />
        <DirectWhitelistCard onHome />
      </div>
      <HomeSpeedSection />
    </div>
  );
}
