import { Check, Globe, Gauge, Plus, Power, QrCode, RefreshCw, Trash2 } from "lucide-react";
import { StatusPill } from "../components/StatusPill";
import { formatBytes, formatDateTime, formatLatency } from "../utils/format";
import { useAppStore } from "../stores/useAppStore";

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
  const testAllProxies = useAppStore((s) => s.testAllProxies);
  const selectProxy = useAppStore((s) => s.selectProxy);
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

            {/* 订阅启停与快捷选节点 */}
            <div className="flex items-center justify-between gap-3 flex-wrap pt-1">
              <div className="flex items-center gap-2">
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

                {proxies.nodes.length > 0 && (
                  <button
                    type="button"
                    disabled={loading.testingAll || !gateway.enabled}
                    onClick={() => void testAllProxies()}
                    className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-control border border-hairline bg-surface hover:bg-surface-hover disabled:opacity-50 text-[12px] text-ink"
                  >
                    <Gauge className="w-3.5 h-3.5" />
                    {loading.testingAll ? "测速中..." : "全部测速"}
                  </button>
                )}
              </div>

              {proxies.selectedNode && (
                <span className="text-[12px] text-ink-secondary">
                  当前线路：{proxies.selectedNode}
                </span>
              )}
            </div>

            {proxies.nodes.length > 0 && (
              <div className="grid grid-cols-2 gap-2 max-h-[200px] overflow-y-auto pt-1">
                {proxies.nodes.map((node) => {
                  const selected = proxies.selectedNode === node.name;
                  const lat = formatLatency(node.latencyMs, node.tested);
                  return (
                    <button
                      key={node.name}
                      type="button"
                      onClick={() =>
                        void selectProxy(proxies.primaryGroup, node.name)
                      }
                      className={`px-3 py-2 rounded-control border text-left flex items-center justify-between gap-2 transition-colors ${
                        selected
                          ? "border-[var(--accent)] bg-[var(--accent-soft)]/35"
                          : "border-hairline bg-surface hover:bg-surface-hover"
                      }`}
                    >
                      <div className="flex items-center gap-2 min-w-0">
                        <span>{node.flag}</span>
                        <span className="text-[12px] font-medium text-ink truncate">
                          {node.name}
                        </span>
                      </div>
                      <div className="flex items-center gap-1.5 shrink-0">
                        {node.tested && (
                          <span className="text-[11px] text-ink-secondary tabular-nums">
                            {lat.text}
                          </span>
                        )}
                        {selected && (
                          <Check className="w-3.5 h-3.5 text-[var(--accent)]" />
                        )}
                      </div>
                    </button>
                  );
                })}
              </div>
            )}
          </div>
        )}
      </section>
  );
}
