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
  const takeover = useAppStore((s) => s.forceTakeover.enabled);
  const loading = useAppStore((s) => s.loading.bootstrapping);
  const [restoreFailed, setRestoreFailed] = useState(false);
  const direct = useAppStore((s) => s.gateway.directMode);
  const busy = useAppStore((s) => s.loading.togglingDirect || s.loading.togglingGateway || s.loading.togglingTakeover || s.loading.switchingMode);
  const toggleDirect = useAppStore((s) => s.toggleDirect);
  const label = loading ? "正在读取状态" : direct ? "已开启一键直连" : status === "error" ? "代理连接异常" : status === "starting" ? "代理正在连接" : takeover ? "WinGate 正在分流" : enabled ? "正在使用订阅代理" : "WinGate 代理已关闭";

  return (
    <div className="overview-stack">
      <section className="route-hero">
        <div className="route-copy"><span className="route-label"><Route size={14} /> 当前上网方式</span>
          <h2>{label}</h2>
          {recoveryNotice && <p role="status" className="mt-2 text-sm">{recoveryNotice}</p>}
        </div>
        <div className="route-map" aria-hidden="true">
          <span><Laptop size={24} />电脑</span><i />
          <span><Route size={24} />{loading ? "读取中" : takeover || enabled ? "WinGate" : "原有网络"}</span><i />
          <span><Globe2 size={24} />互联网</span>
        </div>
      </section>
      <NetworkAuditPage onHome />
      <section className="hig-card px-5 py-4 flex items-center justify-between gap-5">
        <div><h2 className="text-[15px] font-semibold">一键直连</h2>
          <p className="text-[13px] text-ink-secondary mt-1">开启后，停止 WinGate 代理并关闭 Windows 手动和自动代理。关闭开关会恢复原来的设置和线路。</p>
          <small className="text-ink-secondary">独立 VPN 和在软件内单独设置的代理，仍需在对应软件里关闭。</small>
          {direct && restoreFailed && <button type="button" disabled={busy} className="block mt-1 text-accent underline" onClick={() => void toggleDirect(false, false)}>放弃恢复原线路，保持当前网络</button>}
        </div>
        <div className="flex items-center gap-2 shrink-0"><span className="text-xs text-ink-secondary">{busy ? "切换中…" : direct ? "已开启" : "已关闭"}</span>
          <ToggleSwitch checked={direct} onChange={async (next) => setRestoreFailed(!(await toggleDirect(next)) && !next)} disabled={loading || busy || !isTauriRuntime()} ariaLabel="一键直连" />
        </div>
      </section>
      <div className="grid grid-cols-1 min-[1080px]:grid-cols-2 gap-3 items-start">
        <ForceTakeoverCard />
        <DirectWhitelistCard />
      </div>
      <HomeSpeedSection />
    </div>
  );
}
