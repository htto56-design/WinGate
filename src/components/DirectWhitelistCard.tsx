import { useMemo, useState } from "react";
import { Check, MessageCircle, Plus, Split, X } from "lucide-react";

import { useAppStore } from "../stores/useAppStore";
import { StatusPill } from "./StatusPill";
import { ToggleSwitch } from "./ToggleSwitch";

const EXCLUDED_SUGGESTION_PROCS = new Set([
  "system",
  "svchost.exe",
  "wechat.exe",
  "weixin.exe",
  "wechatappex.exe",
  "wechatplayer.exe",
  "wechatutility.exe",
  "wechatbrowser.exe",
  "qq.exe",
  "qqnt.exe",
  "qqsclauncher.exe",
  "qqprotect.exe",
  "tim.exe",
  "mihomo.exe",
  "wingate.exe",
  "xray.exe",
  "v2ray.exe",
  "v2rayn.exe",
  "sing-box.exe",
  "clash.exe",
  "clash-verge.exe",
]);

/** 仅在展开「添加其他软件」时才订阅正在运行的进程列表，避免白名单卡片每秒随网速重渲染 */
function RunningAppSuggestions({
  customList,
  onPick,
}: {
  customList: string[];
  onPick: (name: string) => void;
}) {
  const topProcesses = useAppStore((s) => s.telemetry.topProcesses);

  const suggestions = useMemo(() => {
    const existing = new Set(customList.map((p) => p.toLowerCase()));
    return topProcesses
      .filter((p) => {
        const lower = p.name.toLowerCase();
        return (
          lower.endsWith(".exe") &&
          !EXCLUDED_SUGGESTION_PROCS.has(lower) &&
          !existing.has(lower)
        );
      })
      .slice(0, 4);
  }, [topProcesses, customList]);

  if (suggestions.length === 0) return null;

  return (
    <div className="flex items-center gap-1.5 flex-wrap">
      <span className="text-[11px] text-ink-secondary">正在运行：</span>
      {suggestions.map((proc) => (
        <button
          key={proc.name}
          type="button"
          onClick={() => onPick(proc.name)}
          className="px-2 py-0.5 rounded-pill text-[11px] bg-sidebar border border-hairline hover:border-[var(--accent)] text-ink transition-colors"
        >
          + {proc.displayName}
        </button>
      ))}
    </div>
  );
}

export function DirectWhitelistCard() {
  const enabled = useAppStore((s) => s.settings.directAppWhitelistEnabled);
  const bypassWechat = useAppStore((s) => s.settings.bypassWechat);
  const bypassQq = useAppStore((s) => s.settings.bypassQq);
  const customList = useAppStore((s) => s.settings.customDirectProcesses);
  const gatewayEnabled = useAppStore((s) => s.gateway.enabled);
  const takeoverEnabled = useAppStore((s) => s.forceTakeover.enabled);
  const updateSettings = useAppStore((s) => s.updateSettings);

  const [showAddBox, setShowAddBox] = useState(false);
  const [customInput, setCustomInput] = useState("");

  const isCoreRunning = gatewayEnabled || takeoverEnabled;
  const activeCount =
    (bypassWechat ? 1 : 0) + (bypassQq ? 1 : 0) + customList.length;

  const handleMasterToggle = (next: boolean) => {
    const patch =
      next && !bypassWechat && !bypassQq && customList.length === 0
        ? {
            directAppWhitelistEnabled: true,
            bypassWechat: true,
            bypassQq: true,
          }
        : { directAppWhitelistEnabled: next };
    const msg = next
      ? "已开启：微信 / QQ 强制走本地宽带，不走代理"
      : "已关闭直连白名单";
    void updateSettings(patch, msg);
  };

  const handleToggleWechat = () => {
    if (!enabled) {
      void updateSettings(
        { directAppWhitelistEnabled: true, bypassWechat: true },
        "微信已设为强制不走代理"
      );
      return;
    }
    const next = !bypassWechat;
    void updateSettings(
      { bypassWechat: next },
      next ? "微信已设为强制不走代理" : "已取消微信的强制直连"
    );
  };

  const handleToggleQq = () => {
    if (!enabled) {
      void updateSettings(
        { directAppWhitelistEnabled: true, bypassQq: true },
        "QQ 已设为强制不走代理"
      );
      return;
    }
    const next = !bypassQq;
    void updateSettings(
      { bypassQq: next },
      next ? "QQ 已设为强制不走代理" : "已取消 QQ 的强制直连"
    );
  };

  const handleAddCustom = (rawName?: string) => {
    const trimmed = (rawName ?? customInput).trim();
    if (!trimmed) return;
    const normalized = trimmed.toLowerCase().endsWith(".exe")
      ? trimmed
      : `${trimmed}.exe`;
    if (customList.some((p) => p.toLowerCase() === normalized.toLowerCase())) {
      setCustomInput("");
      return;
    }
    setCustomInput("");
    setShowAddBox(false);
    void updateSettings(
      {
        directAppWhitelistEnabled: true,
        customDirectProcesses: [...customList, normalized],
      },
      `已将 ${normalized} 设为不走代理`
    );
  };

  const handleRemoveCustom = (target: string) => {
    void updateSettings(
      { customDirectProcesses: customList.filter((p) => p !== target) },
      `已移除 ${target}`
    );
  };

  const wechatActive = enabled && bypassWechat;
  const qqActive = enabled && bypassQq;

  return (
    <section
      className={`hig-card p-4 flex flex-col justify-between gap-3 h-full transition-colors ${
        enabled && activeCount > 0 && isCoreRunning
          ? "border-[var(--status-green)]/45 bg-[var(--status-green-soft)]/15"
          : ""
      }`}
    >
      <div className="space-y-3">
        {/* 头部：标题 + 状态 + 总开关 */}
        <div className="flex items-start justify-between gap-3">
          <div className="flex items-center gap-2.5 min-w-0">
            <div
              className={`w-9 h-9 rounded-control flex items-center justify-center shrink-0 ${
                enabled && activeCount > 0
                  ? "bg-[var(--status-green-soft)] text-[var(--status-green)]"
                  : "bg-sidebar text-ink-secondary"
              }`}
            >
              <Split className="w-[18px] h-[18px]" strokeWidth={1.75} />
            </div>
            <div className="min-w-0">
              <div className="flex items-center gap-2 flex-wrap">
                <h2 className="text-[15px] font-semibold text-ink">
                  选择直接联网的软件
                </h2>
                {enabled && activeCount > 0 ? (
                  <StatusPill tone={isCoreRunning ? "green" : "blue"} dot>
                    {isCoreRunning ? "生效中" : "已开启"}
                  </StatusPill>
                ) : (
                  <StatusPill tone="neutral" dot>
                    已关闭
                  </StatusPill>
                )}
              </div>
              <p className="text-[12px] text-ink-secondary mt-0.5">
                勾选的软件会使用本地网络。可在下方添加其他软件。
              </p>
            </div>
          </div>

          <ToggleSwitch
            checked={enabled}
            onChange={handleMasterToggle}
            ariaLabel="启用直连软件规则"
          />
        </div>

        {/* 微信 / QQ 双大号快捷选择 */}
        <div className="grid grid-cols-2 gap-2.5">
          <button
            type="button"
            onClick={handleToggleWechat}
            className={`px-3 py-2.5 rounded-control border text-left transition-all cursor-pointer flex items-center justify-between gap-2 ${
              wechatActive
                ? "border-[var(--status-green)]/55 bg-[var(--status-green-soft)]/35 text-ink"
                : "border-hairline bg-sidebar/70 text-ink-secondary hover:border-[var(--accent)]/50 hover:text-ink"
            }`}
          >
            <div className="min-w-0">
              <div className="flex items-center gap-1.5 text-[13px] font-medium text-ink">
                <MessageCircle
                  className={`w-3.5 h-3.5 shrink-0 ${
                    wechatActive
                      ? "text-[var(--status-green)]"
                      : "text-ink-secondary"
                  }`}
                  strokeWidth={1.75}
                />
                <span>微信</span>
              </div>
              <div className="text-[11px] text-ink-secondary mt-0.5 truncate">
                含新版微信与小程序
              </div>
            </div>
            <span
              className={`w-5 h-5 rounded-full flex items-center justify-center shrink-0 transition-colors ${
                wechatActive
                  ? "bg-[var(--status-green)] text-white"
                  : "border border-hairline bg-surface"
              }`}
            >
              {wechatActive && <Check className="w-3 h-3" strokeWidth={2.5} />}
            </span>
          </button>

          <button
            type="button"
            onClick={handleToggleQq}
            className={`px-3 py-2.5 rounded-control border text-left transition-all cursor-pointer flex items-center justify-between gap-2 ${
              qqActive
                ? "border-[var(--status-green)]/55 bg-[var(--status-green-soft)]/35 text-ink"
                : "border-hairline bg-sidebar/70 text-ink-secondary hover:border-[var(--accent)]/50 hover:text-ink"
            }`}
          >
            <div className="min-w-0">
              <div className="flex items-center gap-1.5 text-[13px] font-medium text-ink">
                <MessageCircle
                  className={`w-3.5 h-3.5 shrink-0 ${
                    qqActive
                      ? "text-[var(--status-green)]"
                      : "text-ink-secondary"
                  }`}
                  strokeWidth={1.75}
                />
                <span>QQ</span>
              </div>
              <div className="text-[11px] text-ink-secondary mt-0.5 truncate">
                含新版 QQ 与 TIM
              </div>
            </div>
            <span
              className={`w-5 h-5 rounded-full flex items-center justify-center shrink-0 transition-colors ${
                qqActive
                  ? "bg-[var(--status-green)] text-white"
                  : "border border-hairline bg-surface"
              }`}
            >
              {qqActive && <Check className="w-3 h-3" strokeWidth={2.5} />}
            </span>
          </button>
        </div>
      </div>

      {/* 底部：其他自定义不走代理的软件 */}
      <div className="space-y-2 pt-2.5 border-t border-hairline">
        <div className="flex items-center justify-between gap-2 flex-wrap">
          <div className="flex items-center gap-1.5 flex-wrap min-w-0">
            {customList.map((proc) => (
              <span
                key={proc}
                className="inline-flex items-center gap-1 px-2 py-0.5 rounded-pill text-[11px] border bg-sidebar border-hairline text-ink"
              >
                <span className="max-w-[120px] truncate">{proc}</span>
                <button
                  type="button"
                  onClick={() => handleRemoveCustom(proc)}
                  className="text-ink-secondary hover:text-[var(--status-red)]"
                  aria-label={`移除 ${proc}`}
                >
                  <X className="w-3 h-3" strokeWidth={2} />
                </button>
              </span>
            ))}

            <button
              type="button"
              onClick={() => setShowAddBox((v) => !v)}
              className="inline-flex items-center gap-1 px-2 py-0.5 rounded-pill text-[11px] font-medium text-[var(--accent)] hover:bg-[var(--accent-soft)] transition-colors cursor-pointer"
            >
              <Plus className="w-3 h-3" strokeWidth={2} />
              <span>{showAddBox ? "收起" : "添加其他软件"}</span>
            </button>
          </div>
        </div>

        {showAddBox && (
          <div className="space-y-2 pt-1">
            <form
              onSubmit={(e) => {
                e.preventDefault();
                handleAddCustom();
              }}
              className="flex items-center gap-1.5"
            >
              <input
                type="text"
                value={customInput}
                onChange={(e) => setCustomInput(e.target.value)}
                placeholder="输入软件文件名，例如 baidunetdisk.exe"
                className="flex-1 min-w-0 px-2.5 py-1 rounded-control bg-canvas border border-hairline text-[12px] text-ink focus:outline-none focus:border-[var(--accent)]"
              />
              <button
                type="submit"
                className="shrink-0 px-2.5 py-1 rounded-control bg-[var(--accent)] hover:bg-[var(--accent-hover)] text-white text-[12px] font-medium transition-colors"
              >
                添加
              </button>
            </form>

            <RunningAppSuggestions
              customList={customList}
              onPick={(name) => handleAddCustom(name)}
            />
          </div>
        )}
      </div>
    </section>
  );
}
