import {
  Activity,
  Check,
  Download,
  Globe,
  Info,
  Plus,
  Power,
  QrCode,
  RefreshCw,
  Square,
  Trash2,
  Wifi,
} from "lucide-react";
import { StatusPill } from "../components/StatusPill";
import { formatBytes, formatDateTime } from "../utils/format";
import { isTauriRuntime } from "../api/tauri";
import { useAppStore } from "../stores/useAppStore";
import {
  displaySample,
  type MeasureKind,
  resultKey,
  useNodeMeasurements,
} from "../stores/nodeMeasurements";

export function SubscriptionsPage() {
  const gateway = useAppStore((s) => s.gateway);
  const subscriptions = useAppStore((s) => s.subscriptions);
  const proxies = useAppStore((s) => s.proxies);
  const loading = useAppStore((s) => s.loading);
  const setSubModalOpen = useAppStore((s) => s.setSubModalOpen);
  const refreshSubscription = useAppStore((s) => s.refreshSubscription);
  const selectSubscription = useAppStore((s) => s.selectSubscription);
  const deleteSubscription = useAppStore((s) => s.deleteSubscription);
  const toggleGateway = useAppStore((s) => s.toggleGateway);
  const selectProxy = useAppStore((s) => s.selectProxy);
  const setInspector = useAppStore((s) => s.setInspector);

  const { results, job, stopping, run: runMeasure, stop: stopMeasure } = useNodeMeasurements();
  const activeSubId = subscriptions.find((s) => s.isActive)?.id ?? "";
  const nodeNames = proxies.nodes.map((n) => n.name);
  const canMeasure = Boolean(activeSubId && nodeNames.length > 0 && isTauriRuntime());

  const runKind = (kind: MeasureKind, targets: string[]) => {
    if (!activeSubId || !targets.length) return;
    void runMeasure(activeSubId, targets, kind);
  };

  const renderMetricTone = (
    sample: ReturnType<typeof useNodeMeasurements.getState>["results"][string][MeasureKind] | undefined,
    active: boolean
  ) => {
    if (active) return "border-[var(--accent)]/40 bg-[var(--accent-soft)]/30 text-[var(--accent)]";
    if (sample?.value != null) return "border-emerald-500/30 bg-emerald-500/10 text-emerald-700 dark:text-emerald-300";
    if (sample?.error) return "border-rose-500/30 bg-rose-500/10 text-rose-600 dark:text-rose-300";
    return "border-hairline bg-sidebar text-ink-secondary";
  };
  return (
      <section className="hig-card p-5 space-y-4">
        <div className="flex items-center justify-between gap-4 flex-wrap">
          <div>
            <div className="flex items-center gap-2">
              <Globe className="w-4 h-4 text-[var(--accent)]" strokeWidth={1.75} />
              <h2 className="text-[14px] font-semibold text-ink">
                线路列表
              </h2>
              {subscriptions.length > 0 && (
                <StatusPill tone="blue">
                  已导入 {subscriptions.length} 条
                </StatusPill>
              )}
            </div>
            <p className="text-[12px] text-ink-secondary mt-0.5">
              把订阅链接粘贴到「添加订阅」，或用「扫码添加」导入二维码。只使用其他代理软件时可以跳过。
            </p>
          </div>

          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={() => {
                setSubModalOpen(true, "qr");
              }}
              className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-control border border-hairline bg-surface hover:bg-surface-hover text-[13px] text-ink transition-colors"
            >
              <QrCode className="w-3.5 h-3.5 text-[var(--accent)]" />
              扫码添加
            </button>
            <button
              type="button"
              onClick={() => {
                setSubModalOpen(true, "link");
              }}
              className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-control bg-[var(--accent)] hover:bg-[var(--accent-hover)] text-white text-[13px] font-medium transition-colors"
            >
              <Plus className="w-3.5 h-3.5" />
              添加订阅
            </button>
          </div>
        </div>

        {subscriptions.length > 0 && (
          <div className="space-y-3 pt-2 border-t border-hairline">
            {subscriptions.map((sub) => {
              const total = sub.totalBytes ?? 0;
              const used = (sub.uploadBytes ?? 0) + (sub.downloadBytes ?? 0);
              const isRefreshing = loading.refreshingSubId === sub.id;
              return (
                <div
                  key={sub.id}
                  className="p-3.5 rounded-control bg-sidebar border border-hairline flex items-center justify-between gap-3 flex-wrap"
                >
                  <div className="min-w-0 space-y-0.5">
                    <div className="flex items-center gap-2">
                      <span className="text-[14px] font-medium text-ink truncate">
                        {sub.name}
                      </span>
                      {sub.isActive ? (
                        <StatusPill tone="green">使用中</StatusPill>
                      ) : (
                        <button
                          type="button"
                          onClick={() => void selectSubscription(sub.id)}
                          className="text-[12px] text-[var(--accent)] hover:underline"
                        >
                          启用
                        </button>
                      )}
                    </div>
                    <div className="text-[12px] text-ink-secondary tabular-nums">
                      {sub.nodeCount} 条线路 · 更新于 {formatDateTime(sub.updatedAt)}
                      {total > 0 &&
                        ` · 剩余 ${formatBytes(Math.max(0, total - used))}`}
                    </div>
                  </div>

                  <div className="flex items-center gap-2">
                    <button
                      type="button"
                      disabled={isRefreshing}
                      onClick={() => void refreshSubscription(sub.id)}
                      className="inline-flex items-center gap-1 px-2.5 py-1 rounded-control border border-hairline bg-surface hover:bg-surface-hover text-[12px] text-ink"
                    >
                      <RefreshCw
                        className={`w-3.5 h-3.5 ${isRefreshing ? "animate-spin" : ""}`}
                      />
                      更新
                    </button>
                    <button
                      type="button"
                      onClick={() => void deleteSubscription(sub.id)}
                      className="p-1.5 rounded-control text-ink-secondary hover:text-[var(--status-red)]"
                      aria-label="删除订阅"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                    </button>
                  </div>
                </div>
              );
            })}

            {/* 订阅启停、批量测速与快捷选节点 */}
            <div className="flex items-center justify-between gap-3 flex-wrap pt-1">
              <div className="flex items-center gap-2 flex-wrap">
                <button
                  type="button"
                  disabled={loading.togglingGateway}
                  onClick={() => void toggleGateway(!gateway.enabled)}
                  className={`inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-pill text-[13px] font-medium text-white transition-colors ${
                    gateway.enabled
                      ? "bg-[var(--status-green)]"
                      : "bg-[var(--accent)]"
                  }`}
                >
                  <Power className="w-3.5 h-3.5" />
                  {gateway.enabled ? "暂停订阅代理" : "开启订阅代理"}
                </button>

                <button
                  type="button"
                  disabled={!canMeasure || Boolean(job)}
                  onClick={() => runKind("tcp", nodeNames)}
                  className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-control border border-hairline bg-surface hover:bg-surface-hover disabled:opacity-50 text-[12px] text-ink transition-colors"
                >
                  <Wifi className="w-3.5 h-3.5 text-[var(--accent)]" />
                  测全部 TCP
                </button>
                <button
                  type="button"
                  disabled={!canMeasure || Boolean(job)}
                  onClick={() => runKind("delay", nodeNames)}
                  className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-control border border-hairline bg-surface hover:bg-surface-hover disabled:opacity-50 text-[12px] text-ink transition-colors"
                >
                  <Activity className="w-3.5 h-3.5 text-[var(--accent)]" />
                  测全部真连接
                </button>
                <button
                  type="button"
                  disabled={!canMeasure || Boolean(job)}
                  onClick={() => runKind("download", nodeNames)}
                  className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-control border border-hairline bg-surface hover:bg-surface-hover disabled:opacity-50 text-[12px] text-ink transition-colors"
                >
                  <Download className="w-3.5 h-3.5 text-[var(--accent)]" />
                  测全部下载
                </button>
                {job && (
                  <button
                    type="button"
                    disabled={stopping}
                    onClick={() => void stopMeasure()}
                    className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-control bg-rose-500 hover:bg-rose-600 disabled:opacity-55 text-[12px] font-medium text-white transition-colors"
                  >
                    <Square className="w-3 h-3 fill-current" />
                    {stopping ? "停止中…" : "停止测速"}
                  </button>
                )}
              </div>

              <div className="flex items-center gap-2 text-[12px] text-ink-secondary">
                {job && (
                  <span className="tabular-nums text-[var(--accent)] font-medium">
                    测速进度 [{job.index}/{job.count}] {job.name} ·{" "}
                    {job.kind === "tcp"
                      ? "TCP"
                      : job.kind === "delay"
                      ? "真连接"
                      : job.speed != null
                      ? `${job.speed.toFixed(1)} MB/s`
                      : "下载中"}
                  </span>
                )}
                {proxies.selectedNode && (
                  <span>当前线路：{proxies.selectedNode}</span>
                )}
              </div>
            </div>

            <p className="text-[11px] text-ink-secondary">
              节点测速通过隔离临时内核运行，不会切换首页「独立 TUN 模式」与当前上网链路。
            </p>

            {proxies.nodes.length > 0 && (
              <div className="grid grid-cols-1 min-[960px]:grid-cols-2 gap-2 max-h-[320px] overflow-y-auto pt-1">
                {proxies.nodes.map((node) => {
                  const selected = proxies.selectedNode === node.name;
                  const nodeRes = activeSubId ? results[resultKey(activeSubId, node.name)] : undefined;
                  const isActiveNode = Boolean(job && job.subscription === activeSubId && job.name === node.name);
                  const tcpBusy = isActiveNode && job?.kind === "tcp";
                  const delayBusy = isActiveNode && job?.kind === "delay";
                  const dlBusy = isActiveNode && job?.kind === "download";
                  return (
                    <div
                      key={node.name}
                      className={`px-3 py-2 rounded-control border flex items-center justify-between gap-2 transition-colors ${
                        selected
                          ? "border-[var(--accent)] bg-[var(--accent-soft)]/35"
                          : "border-hairline bg-surface hover:bg-surface-hover"
                      }`}
                    >
                      <button
                        type="button"
                        onClick={() => void selectProxy(proxies.primaryGroup, node.name)}
                        className="min-w-0 flex-1 text-left flex items-center gap-2"
                        title={`点击预选或切换线路：${node.name}`}
                      >
                        <span className="shrink-0">{node.flag}</span>
                        <div className="min-w-0 flex-1">
                          <div className="flex items-center gap-1.5">
                            <span className="text-[12px] font-medium text-ink truncate">
                              {node.name}
                            </span>
                            {selected && (
                              <Check className="w-3.5 h-3.5 text-[var(--accent)] shrink-0" />
                            )}
                          </div>
                          <div className="text-[10px] text-ink-secondary truncate">
                            {node.regionName} · {node.protocol}
                          </div>
                        </div>
                      </button>

                      <div className="flex items-center gap-1 shrink-0 text-[11px] tabular-nums">
                        <button
                          type="button"
                          disabled={!canMeasure || Boolean(job)}
                          onClick={() => runKind("tcp", [node.name])}
                          title={nodeRes?.tcp?.error || "点击单独测 TCP 延迟"}
                          className={`px-1.5 py-0.5 rounded border transition-opacity disabled:opacity-75 ${renderMetricTone(nodeRes?.tcp, tcpBusy)}`}
                        >
                          TCP {tcpBusy ? "…" : displaySample(nodeRes?.tcp, "tcp")}
                        </button>
                        <button
                          type="button"
                          disabled={!canMeasure || Boolean(job)}
                          onClick={() => runKind("delay", [node.name])}
                          title={nodeRes?.delay?.error || "点击单独测真连接延迟"}
                          className={`px-1.5 py-0.5 rounded border transition-opacity disabled:opacity-75 ${renderMetricTone(nodeRes?.delay, delayBusy)}`}
                        >
                          真连 {delayBusy ? "…" : displaySample(nodeRes?.delay, "delay")}
                        </button>
                        <button
                          type="button"
                          disabled={!canMeasure || Boolean(job)}
                          onClick={() => runKind("download", [node.name])}
                          title={nodeRes?.download?.error || "点击单独测下载峰值"}
                          className={`px-1.5 py-0.5 rounded border transition-opacity disabled:opacity-75 ${renderMetricTone(nodeRes?.download, dlBusy)}`}
                        >
                          {dlBusy
                            ? job?.speed != null
                              ? `${job.speed.toFixed(1)} MB/s`
                              : "测速中…"
                            : `下载 ${displaySample(nodeRes?.download, "download")}`}
                        </button>
                        <button
                          type="button"
                          onClick={() => setInspector({ kind: "node", nodeName: node.name })}
                          className="p-1 rounded text-ink-secondary hover:text-ink"
                          aria-label={`查看 ${node.name} 详情`}
                        >
                          <Info className="w-3.5 h-3.5" />
                        </button>
                      </div>
                    </div>
                  );
                })}
              </div>
            )}
          </div>
        )}
      </section>
  );
}
