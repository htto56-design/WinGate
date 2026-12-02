import { useEffect, useMemo, useState } from "react";
import {
  Activity,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Cpu,
  FolderOpen,
  Layers,
  Loader2,
  PowerOff,
  RefreshCw,
  Search,
  Shield,
  Split,
  Trash2,
  X,
} from "lucide-react";

import { StatusPill } from "../components/StatusPill";
import { ToggleSwitch } from "../components/ToggleSwitch";
import { useAppStore } from "../stores/useAppStore";
import type { BackgroundProcessGroup } from "../types";
import { formatBytes, formatDateTime, formatSpeed } from "../utils/format";

type GroupFilter = "unimportant" | "normal" | "all";

function formatMb(bytes: number): string {
  if (bytes <= 0) return "0 MB";
  const mb = bytes / (1024 * 1024);
  if (mb >= 1024) return `${(mb / 1024).toFixed(2)} GB`;
  return `${mb < 10 ? mb.toFixed(1) : Math.round(mb)} MB`;
}

function GroupRouteBadge({ group }: { group: BackgroundProcessGroup }) {
  const totalOut =
    group.routeBroadband + group.routeDirect + group.routeProxy;
  if (group.directEnabled) {
    if (group.routeProxy > 0 && group.routeBypassedByTun > 0) {
      return (
        <StatusPill tone="amber" dot>
          已设直连（其中 {group.routeBypassedByTun} 条被外部接管截获）
        </StatusPill>
      );
    }
    return (
      <StatusPill tone="green" dot>
        {totalOut > 0
          ? `本地宽带 ${group.routeBroadband + group.routeDirect} 条`
          : "已设本地直连"}
      </StatusPill>
    );
  }
  if (group.directPartial) {
    return (
      <StatusPill tone="amber" dot>
        部分子进程走本地网络
      </StatusPill>
    );
  }
  if (group.routeProxy > 0) {
    return (
      <StatusPill tone="blue" dot>
        正在走代理 ({group.routeProxy} 条)
      </StatusPill>
    );
  }
  if (group.routeBroadband + group.routeDirect > 0) {
    return (
      <StatusPill tone="neutral">
        当前宽带 {group.routeBroadband + group.routeDirect} 条
      </StatusPill>
    );
  }
  return null;
}

export function BackgroundAppsPage() {
  const scan = useAppStore((s) => s.backgroundScan);
  const lastResult = useAppStore((s) => s.lastTerminateResult);
  const conflictTunName = useAppStore((s) => s.telemetry.conflictTunName);
  const scanning = useAppStore((s) => s.loading.scanningBackground);
  const terminatingId = useAppStore((s) => s.loading.terminatingGroupId);
  const togglingDirectId = useAppStore((s) => s.loading.togglingGroupDirectId);
  const uninstallingWidgets = useAppStore(
    (s) => s.loading.uninstallingWidgets
  );

  const scanBackgroundProcesses = useAppStore(
    (s) => s.scanBackgroundProcesses
  );
  const terminateBackgroundGroup = useAppStore(
    (s) => s.terminateBackgroundGroup
  );
  const clearTerminateResult = useAppStore((s) => s.clearTerminateResult);
  const setBackgroundGroupDirect = useAppStore(
    (s) => s.setBackgroundGroupDirect
  );
  const uninstallWindowsWidgets = useAppStore(
    (s) => s.uninstallWindowsWidgets
  );

  const [filter, setFilter] = useState<GroupFilter>("unimportant");
  const [keyword, setKeyword] = useState("");
  const [autoRefresh, setAutoRefresh] = useState(true);
  const [expandedIds, setExpandedIds] = useState<Record<string, boolean>>({});
  const [confirmGroupId, setConfirmGroupId] = useState<string | null>(null);
  const [confirmAllUnimportant, setConfirmAllUnimportant] = useState(false);
  const [showProtected, setShowProtected] = useState(false);

  const busy = Boolean(
    terminatingId || togglingDirectId || uninstallingWidgets
  );

  // 首次进入立即扫描；开启自动刷新时每 3 秒动态更新（操作过程中暂停以免卡片跳动）
  useEffect(() => {
    void scanBackgroundProcesses(false);
  }, [scanBackgroundProcesses]);

  useEffect(() => {
    if (!autoRefresh) return;
    const timer = window.setInterval(() => {
      if (document.visibilityState === "visible" && !busy) {
        void scanBackgroundProcesses(true);
      }
    }, 3000);
    return () => window.clearInterval(timer);
  }, [autoRefresh, busy, scanBackgroundProcesses]);

  const unimportantGroups = useMemo(
    () =>
      (scan?.groups ?? []).filter((g) => g.importance === "unimportant"),
    [scan]
  );

  const protectedGroups = useMemo(
    () => (scan?.groups ?? []).filter((g) => g.importance === "protected"),
    [scan]
  );

  const visibleGroups = useMemo(() => {
    const q = keyword.trim().toLowerCase();
    return (scan?.groups ?? []).filter((g) => {
      if (g.importance === "protected") return false;
      if (filter === "unimportant" && g.importance !== "unimportant") {
        return false;
      }
      if (filter === "normal" && g.importance !== "normal") {
        return false;
      }
      if (!q) return true;
      return (
        g.title.toLowerCase().includes(q) ||
        g.reason.toLowerCase().includes(q) ||
        g.exeNames.some((e) => e.toLowerCase().includes(q)) ||
        g.processes.some(
          (p) =>
            p.name.toLowerCase().includes(q) ||
            p.displayName.toLowerCase().includes(q) ||
            p.exePath.toLowerCase().includes(q)
        )
      );
    });
  }, [scan, filter, keyword]);

  const directEnabledGroupCount = useMemo(
    () =>
      (scan?.groups ?? []).filter(
        (g) => g.canTerminate && (g.directEnabled || g.directPartial)
      ).length,
    [scan]
  );

  const allUnimportantDirectEnabled = useMemo(() => {
    if (unimportantGroups.length === 0) return false;
    return unimportantGroups.every((g) => g.directEnabled);
  }, [unimportantGroups]);

  const allUnimportantProcesses = useMemo(
    () => unimportantGroups.flatMap((g) => g.processes),
    [unimportantGroups]
  );
  const allUnimportantExes = useMemo(
    () => unimportantGroups.flatMap((g) => g.exeNames),
    [unimportantGroups]
  );
  const allUnimportantPaths = useMemo(
    () => unimportantGroups.flatMap((g) => g.pathRules),
    [unimportantGroups]
  );

  const toggleExpand = (id: string) => {
    setExpandedIds((prev) => ({ ...prev, [id]: !prev[id] }));
  };

  const handleTerminateGroup = async (g: BackgroundProcessGroup) => {
    setConfirmGroupId(null);
    await terminateBackgroundGroup(g.groupId, g.processes, g.exeNames);
  };

  const handleTerminateAllUnimportant = async () => {
    setConfirmAllUnimportant(false);
    if (allUnimportantProcesses.length === 0) return;
    await terminateBackgroundGroup(
      "__all_unimportant__",
      allUnimportantProcesses,
      allUnimportantExes
    );
  };

  const renderGroupCard = (g: BackgroundProcessGroup) => {
    const isExpanded = Boolean(expandedIds[g.groupId]);
    const isTerminating = terminatingId === g.groupId;
    const isTogglingDirect = togglingDirectId === g.groupId;
    const totalSpeed = g.downBps + g.upBps;
    const needsConfirm = g.importance === "normal";

    return (
      <div key={g.groupId} className="hig-card overflow-hidden transition-colors">
        <div className="p-4 flex items-start justify-between gap-4 flex-wrap">
          {/* 左侧：软件/家族信息 */}
          <div className="min-w-0 flex-1 space-y-1.5">
            <div className="flex items-center gap-2 flex-wrap">
              <button
                type="button"
                onClick={() => toggleExpand(g.groupId)}
                className="inline-flex items-center gap-1.5 text-left group"
                aria-expanded={isExpanded}
              >
                {isExpanded ? (
                  <ChevronDown className="w-4 h-4 text-ink-secondary shrink-0" />
                ) : (
                  <ChevronRight className="w-4 h-4 text-ink-secondary shrink-0" />
                )}
                <span className="text-[15px] font-semibold text-ink group-hover:text-[var(--accent)] transition-colors">
                  {g.title}
                </span>
              </button>

              <StatusPill
                tone={g.importance === "unimportant" ? "amber" : "blue"}
              >
                {g.importance === "unimportant"
                  ? "可清理延伸后台"
                  : "使用中软件"}
              </StatusPill>

              <span className="text-[12px] text-ink-secondary tabular-nums">
                {g.processCount} 个进程 · {formatMb(g.totalMemoryBytes)}
              </span>

              <GroupRouteBadge group={g} />
            </div>

            <p className="text-[12px] text-ink-secondary pl-[22px]">
              {g.reason}
              {totalSpeed > 0 || g.activeConnections > 0 ? (
                <span className="ml-2 text-ink tabular-nums">
                  · {g.activeConnections} 条联网 · ↓{formatSpeed(g.downBps)} ↑
                  {formatSpeed(g.upBps)}
                </span>
              ) : null}
            </p>

            {/* 若开启了直连但仍被外部虚拟网卡截获，给出清楚的白话原因 */}
            {g.directEnabled && g.routeBypassedByTun > 0 && conflictTunName && (
              <p className="text-[12px] text-[var(--status-amber)] pl-[22px]">
                提示：检测到 {conflictTunName} 正在接管整机网络，这{" "}
                {g.routeBypassedByTun}{" "}
                条连接未经过系统代理；如需强制走本地宽带，请在原软件关闭虚拟网卡并开启 WinGate「电脑代理」。
              </p>
            )}
          </div>

          {/* 右侧：双开关（开关1：一键走本地网络；开关2：一键退出进程；小组件支持一键彻底卸载） */}
          <div className="flex items-center gap-2.5 shrink-0 self-center flex-wrap">
            {g.groupId === "unimportant_win_widgets" && (
              <button
                type="button"
                disabled={busy}
                onClick={() => void uninstallWindowsWidgets()}
                className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-control border border-[var(--status-red)]/45 bg-surface hover:bg-[var(--status-red)] hover:text-white disabled:opacity-50 text-[var(--status-red)] text-[12px] font-medium transition-colors"
              >
                {uninstallingWidgets ? (
                  <Loader2 className="w-3.5 h-3.5 animate-spin" />
                ) : (
                  <Trash2 className="w-3.5 h-3.5" strokeWidth={1.75} />
                )}
                {uninstallingWidgets ? "正在卸载..." : "彻底卸载小组件"}
              </button>
            )}
            <div className="flex items-center gap-2 px-3 py-1.5 rounded-control bg-sidebar border border-hairline">
              <Split className="w-3.5 h-3.5 text-[var(--accent)] shrink-0" />
              <span className="text-[12px] font-medium text-ink">
                走本地网络
              </span>
              {isTogglingDirect ? (
                <Loader2 className="w-4 h-4 animate-spin text-[var(--accent)]" />
              ) : (
                <ToggleSwitch
                  checked={g.directEnabled}
                  disabled={busy}
                  ariaLabel={`${g.title} 走本地网络`}
                  onChange={(next) =>
                    void setBackgroundGroupDirect(
                      g.groupId,
                      g.exeNames,
                      g.pathRules,
                      next
                    )
                  }
                />
              )}
            </div>

            {needsConfirm && confirmGroupId === g.groupId ? (
              <div className="inline-flex items-center gap-1.5">
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => void handleTerminateGroup(g)}
                  className="px-3 py-1.5 rounded-control bg-[var(--status-red)] text-white text-[12px] font-medium hover:brightness-95 transition-all"
                >
                  确认退出 ({g.processCount})
                </button>
                <button
                  type="button"
                  onClick={() => setConfirmGroupId(null)}
                  className="px-2.5 py-1.5 rounded-control border border-hairline bg-surface text-[12px] text-ink-secondary hover:text-ink"
                >
                  取消
                </button>
              </div>
            ) : !g.canTerminate ? (
              <StatusPill tone="green">锁定免杀保护</StatusPill>
            ) : (
              <button
                type="button"
                disabled={busy || !g.canTerminate}
                onClick={() => {
                  if (needsConfirm) {
                    setConfirmGroupId(g.groupId);
                  } else {
                    void handleTerminateGroup(g);
                  }
                }}
                className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-control border border-[var(--status-red)]/35 bg-[var(--status-red-soft)] hover:bg-[var(--status-red)] hover:text-white disabled:opacity-50 text-[var(--status-red)] text-[12px] font-medium transition-colors"
              >
                {isTerminating ? (
                  <Loader2 className="w-3.5 h-3.5 animate-spin" />
                ) : (
                  <PowerOff className="w-3.5 h-3.5" strokeWidth={1.75} />
                )}
                {isTerminating ? "退出并复检..." : "一键退出"}
              </button>
            )}
          </div>
        </div>

        {/* 展开后展示同家族所有子进程与延伸组件明细 */}
        {isExpanded && (
          <div className="border-t border-hairline bg-sidebar/55 divide-y divide-hairline">
            {g.processes.map((proc) => (
              <div
                key={`${proc.pid}-${proc.name}`}
                className="px-5 py-2.5 flex items-center justify-between gap-3 text-[12px]"
              >
                <div className="min-w-0 flex-1 space-y-0.5">
                  <div className="flex items-center gap-2 flex-wrap">
                    <span className="font-medium text-ink">
                      {proc.displayName}
                    </span>
                    <span className="text-ink-secondary tabular-nums">
                      {proc.name} · 编号 #{proc.pid}
                    </span>
                    {proc.hasWindow && (
                      <StatusPill tone="blue">有桌面窗口</StatusPill>
                    )}
                    {proc.directRouted && (
                      <StatusPill tone="green">本地直连中</StatusPill>
                    )}
                  </div>
                  {proc.exePath && (
                    <div className="flex items-center gap-1 text-[11px] text-ink-secondary truncate">
                      <FolderOpen className="w-3 h-3 shrink-0" />
                      <span className="truncate select-text">{proc.exePath}</span>
                    </div>
                  )}
                </div>

                <div className="flex items-center gap-3 shrink-0 tabular-nums">
                  <span className="text-ink-secondary">
                    {formatMb(proc.memoryBytes)}
                  </span>
                  {proc.activeConnections > 0 && (
                    <span className="text-ink">
                      {proc.activeConnections} 连接
                    </span>
                  )}
                  {g.canTerminate && (
                    <button
                      type="button"
                      disabled={busy}
                      onClick={() =>
                        void terminateBackgroundGroup(
                          `${g.groupId}-${proc.pid}`,
                          [proc],
                          []
                        )
                      }
                      className="px-2 py-1 rounded-[6px] border border-hairline bg-surface hover:border-[var(--status-red)] hover:text-[var(--status-red)] text-ink-secondary transition-colors"
                    >
                      退出此项
                    </button>
                  )}
                </div>
              </div>
            ))}
          </div>
        )}
      </div>
    );
  };

  return (
    <div className="space-y-5">
      {/* 顶部动态监控指标卡 */}
      <section className="grid grid-cols-3 gap-3">
        <div className="hig-card p-3.5 space-y-1">
          <div className="flex items-center justify-between text-[12px] text-ink-secondary">
            <span>不重要/延伸后台</span>
            <Layers
              className="w-3.5 h-3.5 text-[var(--status-amber)]"
              strokeWidth={1.6}
            />
          </div>
          <div className="text-[19px] font-semibold text-ink tabular-nums">
            {scan?.unimportantGroupCount ?? 0} 组（
            {scan?.unimportantProcessCount ?? 0} 个进程）
          </div>
          <div className="text-[12px] text-ink-secondary tabular-nums">
            合计占用内存 {formatBytes(scan?.unimportantMemoryBytes ?? 0)}
          </div>
        </div>

        <div className="hig-card p-3.5 space-y-1">
          <div className="flex items-center justify-between text-[12px] text-ink-secondary">
            <span>全部正在运行家族</span>
            <Cpu className="w-3.5 h-3.5 text-ink-secondary" strokeWidth={1.6} />
          </div>
          <div className="text-[19px] font-semibold text-ink tabular-nums">
            {scan ? scan.groups.length : 0} 组（
            {scan?.totalProcessCount ?? 0} 个进程）
          </div>
          <div className="text-[12px] text-ink-secondary tabular-nums">
            {scan?.scannedAt
              ? `上次扫描 ${formatDateTime(scan.scannedAt)}`
              : "正在扫描本机后台..."}
          </div>
        </div>

        <div className="hig-card p-3.5 space-y-1">
          <div className="flex items-center justify-between text-[12px] text-ink-secondary">
            <span>已设本地直连家族</span>
            <Activity
              className="w-3.5 h-3.5 text-[var(--status-green)]"
              strokeWidth={1.6}
            />
          </div>
          <div className="text-[19px] font-semibold text-ink tabular-nums">
            {directEnabledGroupCount} 组
          </div>
          <div className="text-[12px] text-ink-secondary">
            与主页「直连软件」自动实时同步
          </div>
        </div>
      </section>

      {/* 不重要服务快捷总开关栏（一键全部退出 / 全部走本地网络） */}
      <section className="hig-card px-5 py-4 flex items-center justify-between gap-4 flex-wrap bg-sidebar/55">
        <div className="space-y-0.5 min-w-0">
          <div className="text-[15px] font-semibold text-ink flex items-center gap-2">
            <span>不重要延伸后台快捷处理</span>
            <StatusPill tone="amber" dot>
              {unimportantGroups.length} 组待处理
            </StatusPill>
          </div>
          <p className="text-[12px] text-ink-secondary">
            仅列出经核实的 WPS 延伸同步、软件升级器、遥测与资讯推送；TranslucentTB、EarTrumpet、网易 UU 远程（GameViewer）及系统热键/驱动服务均已底层锁定免杀保护，绝不误关。
          </p>
        </div>

        <div className="flex items-center gap-3 shrink-0 flex-wrap">
          <div className="flex items-center gap-2 px-3 py-1.5 rounded-control bg-surface border border-hairline">
            <span className="text-[12px] font-medium text-ink">
              全部不重要服务走本地网络
            </span>
            {togglingDirectId === "__all_unimportant__" ? (
              <Loader2 className="w-4 h-4 animate-spin text-[var(--accent)]" />
            ) : (
              <ToggleSwitch
                checked={allUnimportantDirectEnabled}
                disabled={busy || unimportantGroups.length === 0}
                ariaLabel="全部不重要服务走本地网络"
                onChange={(next) =>
                  void setBackgroundGroupDirect(
                    "__all_unimportant__",
                    allUnimportantExes,
                    allUnimportantPaths,
                    next
                  )
                }
              />
            )}
          </div>

          {confirmAllUnimportant ? (
            <div className="inline-flex items-center gap-1.5">
              <button
                type="button"
                disabled={busy}
                onClick={() => void handleTerminateAllUnimportant()}
                className="px-3.5 py-2 rounded-control bg-[var(--status-red)] text-white text-[13px] font-medium hover:brightness-95 transition-all"
              >
                确认退出全部 ({allUnimportantProcesses.length})
              </button>
              <button
                type="button"
                onClick={() => setConfirmAllUnimportant(false)}
                className="px-2.5 py-2 rounded-control border border-hairline bg-surface text-[12px] text-ink-secondary hover:text-ink"
              >
                取消
              </button>
            </div>
          ) : (
            <button
              type="button"
              disabled={busy || allUnimportantProcesses.length === 0}
              onClick={() => setConfirmAllUnimportant(true)}
              className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-control bg-[var(--status-red)] hover:brightness-95 disabled:opacity-50 text-white text-[13px] font-medium transition-all"
            >
              {terminatingId === "__all_unimportant__" ? (
                <Loader2 className="w-4 h-4 animate-spin" />
              ) : (
                <PowerOff className="w-4 h-4" strokeWidth={1.8} />
              )}
              {terminatingId === "__all_unimportant__"
                ? "正在退出并复检..."
                : `一键退出全部不重要 (${allUnimportantProcesses.length})`}
            </button>
          )}
        </div>
      </section>

      {conflictTunName && (
        <section className="hig-card px-4 py-2.5 border-[var(--status-amber)]/45 bg-[var(--status-amber-soft)]/25 text-[12px] text-ink leading-relaxed">
          检测到外部虚拟网卡 <span className="font-medium">{conflictTunName}</span> 正在接管整机流量：开启「走本地网络」后，不走系统代理的桌面软件仍可能被它截获。如需强制全部走本地宽带，请在原代理软件关闭虚拟网卡模式，再开启 WinGate「电脑代理」。
        </section>
      )}

      {/* 动态二次复检反馈条 */}
      {lastResult && (
        <section
          role="status"
          className={`hig-card px-4 py-3 flex items-center justify-between gap-3 ${
            lastResult.allExited
              ? "border-[var(--status-green)]/45 bg-[var(--status-green-soft)]/20"
              : "border-[var(--status-amber)]/45 bg-[var(--status-amber-soft)]/25"
          }`}
        >
          <div className="flex items-center gap-2.5 min-w-0">
            <CheckCircle2
              className={`w-4 h-4 shrink-0 ${
                lastResult.allExited
                  ? "text-[var(--status-green)]"
                  : "text-[var(--status-amber)]"
              }`}
            />
            <span className="text-[13px] text-ink">{lastResult.summary}</span>
          </div>
          <button
            type="button"
            onClick={clearTerminateResult}
            aria-label="关闭复检结果提示"
            className="p-1 rounded-[6px] text-ink-secondary hover:text-ink"
          >
            <X className="w-4 h-4" />
          </button>
        </section>
      )}

      {/* 视图过滤 + 动态自动扫描控制 */}
      <div className="flex items-center justify-between gap-3 flex-wrap">
        <div className="inline-flex items-center p-0.5 rounded-control bg-[var(--bg-control)] border border-hairline/60">
          {(
            [
              {
                id: "unimportant",
                label: `不重要后台 (${unimportantGroups.length})`,
              },
              {
                id: "normal",
                label: `正在使用 (${
                  (scan?.groups ?? []).filter((g) => g.importance === "normal")
                    .length
                })`,
              },
              {
                id: "all",
                label: `全部软件 (${
                  (scan?.groups ?? []).filter(
                    (g) => g.importance !== "protected"
                  ).length
                })`,
              },
            ] as Array<{ id: GroupFilter; label: string }>
          ).map((t) => (
            <button
              key={t.id}
              type="button"
              onClick={() => setFilter(t.id)}
              className={`px-3 py-1.5 rounded-[6px] text-[13px] font-medium transition-all ${
                filter === t.id
                  ? "bg-surface text-ink shadow-[0_1px_2px_rgba(0,0,0,0.08)]"
                  : "text-ink-secondary hover:text-ink"
              }`}
            >
              {t.label}
            </button>
          ))}
        </div>

        <div className="flex items-center gap-2.5 flex-wrap">
          <div className="relative">
            <Search className="w-3.5 h-3.5 text-ink-secondary absolute left-2.5 top-1/2 -translate-y-1/2 pointer-events-none" />
            <input
              type="text"
              value={keyword}
              onChange={(e) => setKeyword(e.target.value)}
              placeholder="搜软件名、WPS 或路径"
              className="w-[200px] pl-8 pr-2.5 py-1.5 rounded-control bg-sidebar border border-hairline text-[13px] text-ink placeholder:text-ink-secondary/70 focus:outline-none focus:border-[var(--accent)]"
            />
          </div>

          <label className="inline-flex items-center gap-1.5 text-[12px] text-ink-secondary cursor-pointer select-none">
            <ToggleSwitch
              checked={autoRefresh}
              onChange={setAutoRefresh}
              ariaLabel="每 3 秒自动动态扫描"
            />
            <span>自动扫描</span>
          </label>

          <button
            type="button"
            disabled={scanning}
            onClick={() => void scanBackgroundProcesses(false)}
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-control border border-hairline bg-surface hover:bg-surface-hover text-[13px] text-ink transition-colors"
          >
            <RefreshCw
              className={`w-3.5 h-3.5 text-ink-secondary ${
                scanning ? "animate-spin" : ""
              }`}
            />
            立即扫描
          </button>
        </div>
      </div>

      {/* 软件家族列表 */}
      {visibleGroups.length === 0 ? (
        <div className="hig-group-box p-7 text-center text-[13px] text-ink-secondary">
          {keyword.trim()
            ? "没有找到匹配该名称或路径的后台进程组"
            : filter === "unimportant"
            ? "太棒了，当前没有发现多余的不重要延伸后台进程"
            : "暂未扫到符合条件的进程"}
        </div>
      ) : (
        <div className="space-y-3">{visibleGroups.map(renderGroupCard)}</div>
      )}

      {/* 系统关键与代理核心保护区（默认折叠，防止误关） */}
      {protectedGroups.length > 0 && (
        <section className="hig-card overflow-hidden">
          <button
            type="button"
            onClick={() => setShowProtected((v) => !v)}
            className="w-full px-5 py-3.5 flex items-center justify-between text-left hover:bg-surface-hover transition-colors"
            aria-expanded={showProtected}
          >
            <div className="flex items-center gap-2">
              <Shield className="w-4 h-4 text-[var(--accent)]" />
              <span className="text-[13px] font-medium text-ink">
                受保护的系统关键组件、常驻工具与代理核心（{protectedGroups.length} 组 ·{" "}
                {protectedGroups.reduce((sum, g) => sum + g.processCount, 0)}{" "}
                个进程，锁定免杀严禁退出）
              </span>
            </div>
            {showProtected ? (
              <ChevronDown className="w-4 h-4 text-ink-secondary" />
            ) : (
              <ChevronRight className="w-4 h-4 text-ink-secondary" />
            )}
          </button>
          {showProtected && (
            <div className="border-t border-hairline divide-y divide-hairline bg-sidebar/40">
              {protectedGroups.map((pg) => (
                <div
                  key={pg.groupId}
                  className="px-5 py-3 flex items-center justify-between gap-4 text-[12px]"
                >
                  <div className="min-w-0">
                    <div className="font-medium text-ink">{pg.title}</div>
                    <div className="text-ink-secondary mt-0.5">{pg.reason}</div>
                  </div>
                  <div className="flex items-center gap-2 shrink-0 tabular-nums">
                    <span className="text-ink-secondary">
                      {pg.processCount} 进程 · {formatMb(pg.totalMemoryBytes)}
                    </span>
                    <StatusPill tone="neutral">受保护</StatusPill>
                  </div>
                </div>
              ))}
            </div>
          )}
        </section>
      )}
    </div>
  );
}
