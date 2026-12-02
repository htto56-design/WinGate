import { useId, useMemo, useState } from "react";
import { FolderOpen, Plus } from "lucide-react";

import { api, isTauriRuntime } from "../api/tauri";
import { useAppStore } from "../stores/useAppStore";
import type { TelemetrySnapshot } from "../types";
import { StatusPill } from "./StatusPill";

export interface RouteAgg {
  directCount: number;
  proxyCount: number;
  tunCount: number;
}

/** 汇总一组关联进程名的当前真实连接路由统计 */
export function aggregateAppRouteStats(
  files: readonly string[],
  appRoutes: TelemetrySnapshot["appRoutes"] | undefined
): RouteAgg {
  let directCount = 0;
  let proxyCount = 0;
  let tunCount = 0;
  if (!appRoutes) {
    return { directCount, proxyCount, tunCount };
  }
  const seen = new Set<string>();
  for (const file of files) {
    const key = file.trim().toLowerCase();
    if (!key || seen.has(key)) continue;
    seen.add(key);
    const counts = appRoutes[key];
    if (!counts) continue;
    directCount += (counts.broadband ?? 0) + (counts.direct ?? 0);
    proxyCount += counts.proxy ?? 0;
    tunCount += counts.bypassedByTun ?? 0;
  }
  return { directCount, proxyCount, tunCount };
}

/** 规范化用户输入的程序文件名（支持粘贴路径、自动补全 .exe 后缀，拦截非法字符） */
export function sanitizeExeInput(raw: string): string {
  const base = raw
    .trim()
    .replace(/^["']|["']$/g, "")
    .split(/[\\/]/)
    .pop()
    ?.trim();
  if (!base || /[<>:"|?*,\u0000-\u001f]/.test(base)) {
    return "";
  }
  const lower = base.toLowerCase();
  const normalized = lower.endsWith(".exe") ? lower : `${lower}.exe`;
  if (normalized.length <= 4 || normalized.length > 255) {
    return "";
  }
  return normalized;
}

/** 紧跟在软件名称后的紧凑单行实时连接状态徽章 */
export function AppRouteInlineBadge({
  files,
  preferProxyLabel = false,
}: {
  files: readonly string[];
  preferProxyLabel?: boolean;
}) {
  const appRoutes = useAppStore((s) => s.telemetry.appRoutes);
  const conflictTunOwner = useAppStore((s) => s.telemetry.conflictTunOwner);
  const conflictTunName = useAppStore((s) => s.telemetry.conflictTunName);
  const wingateTunActive = useAppStore((s) => s.telemetry.wingateTunActive);

  const { directCount, proxyCount, tunCount } = aggregateAppRouteStats(
    files,
    appRoutes
  );

  if (directCount > 0 && proxyCount === 0) {
    return (
      <StatusPill tone="green" className="text-[11px] px-2 py-0.5 whitespace-nowrap tabular-nums">
        本地直连 {directCount} 条
      </StatusPill>
    );
  }

  if (directCount > 0 && proxyCount > 0) {
    return (
      <StatusPill tone="amber" className="text-[11px] px-2 py-0.5 whitespace-nowrap tabular-nums">
        直连 {directCount} · 代理 {proxyCount} 条
      </StatusPill>
    );
  }

  if (tunCount > 0) {
    const shortOwner = conflictTunOwner?.startsWith("v2rayN")
      ? "v2rayN 虚拟网卡"
      : conflictTunName || "原软件 TUN";
    return (
      <StatusPill tone="blue" className="text-[11px] px-2 py-0.5 whitespace-nowrap tabular-nums">
        {shortOwner} 接管 {tunCount} 条
      </StatusPill>
    );
  }

  if (proxyCount > 0) {
    const label =
      preferProxyLabel && wingateTunActive
        ? `WinGate 代理 ${proxyCount} 条`
        : `走代理 ${proxyCount} 条`;
    return (
      <StatusPill tone="blue" className="text-[11px] px-2 py-0.5 whitespace-nowrap tabular-nums">
        {label}
      </StatusPill>
    );
  }

  return (
    <span className="inline-flex items-center px-2 py-0.5 rounded-pill bg-sidebar border border-hairline/70 text-[11px] text-ink-secondary whitespace-nowrap">
      等待新连接
    </span>
  );
}

const IGNORED_SUGGEST_EXES = new Set([
  "system",
  "svchost.exe",
  "mihomo.exe",
  "xray.exe",
  "v2rayn.exe",
  "v2ray.exe",
  "sing-box.exe",
  "clash.exe",
  "clash-verge.exe",
  "wingate.exe",
]);

/** 紧凑的一行添加 .exe 控件：支持手动输入、下拉联想当前联网软件，以及弹窗选择本机 .exe 文件 */
export function ExeAddBar({
  placeholder,
  addLabel = "添加",
  disabled = false,
  onAddExe,
}: {
  placeholder: string;
  addLabel?: string;
  disabled?: boolean;
  onAddExe: (exeName: string) => Promise<boolean>;
}) {
  const listId = useId();
  const topProcesses = useAppStore((s) => s.telemetry.topProcesses);
  const pushToast = useAppStore((s) => s.pushToast);
  const [input, setInput] = useState("");
  const [busy, setBusy] = useState(false);

  const suggestions = useMemo(() => {
    const out: { name: string; label: string }[] = [];
    const seen = new Set<string>();
    for (const p of topProcesses) {
      const lower = p.name.toLowerCase();
      if (!lower.endsWith(".exe") || IGNORED_SUGGEST_EXES.has(lower) || seen.has(lower)) {
        continue;
      }
      seen.add(lower);
      out.push({ name: p.name, label: p.displayName });
    }
    return out;
  }, [topProcesses]);

  const submitName = async (raw: string) => {
    const clean = sanitizeExeInput(raw);
    if (!clean) {
      pushToast("warning", "请输入有效的 .exe 程序名，或点右侧选择文件");
      return;
    }
    setBusy(true);
    try {
      if (await onAddExe(clean)) {
        setInput("");
      }
    } finally {
      setBusy(false);
    }
  };

  const pickFile = async () => {
    if (!isTauriRuntime()) return;
    setBusy(true);
    try {
      const picked = await api.pickRouteExecutable();
      if (!picked) return;
      const clean = sanitizeExeInput(picked);
      if (clean) {
        await onAddExe(clean);
      }
    } catch (err) {
      pushToast("error", "选择程序失败：" + String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="flex items-center gap-1.5 pt-1">
      <input
        type="text"
        list={listId}
        value={input}
        disabled={disabled || busy}
        onChange={(e) => setInput(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            e.preventDefault();
            void submitName(input);
          }
        }}
        placeholder={placeholder}
        className="min-w-0 flex-1 px-2.5 py-1 rounded-control bg-sidebar border border-hairline text-[12px] text-ink placeholder:text-ink-secondary/70 focus:outline-none focus:border-[var(--accent)]"
      />
      <datalist id={listId}>
        {suggestions.map((item) => (
          <option key={item.name} value={item.name}>
            {item.label}
          </option>
        ))}
      </datalist>
      <button
        type="button"
        disabled={disabled || busy || !input.trim()}
        onClick={() => void submitName(input)}
        className="shrink-0 inline-flex items-center gap-1 px-2.5 py-1 rounded-control bg-[var(--accent)] hover:bg-[var(--accent-hover)] disabled:opacity-50 text-white text-[12px] font-medium transition-colors"
      >
        <Plus className="w-3 h-3" />
        {addLabel}
      </button>
      {isTauriRuntime() && (
        <button
          type="button"
          disabled={disabled || busy}
          onClick={() => void pickFile()}
          title="从电脑选择要分流的 .exe 程序"
          className="shrink-0 inline-flex items-center gap-1 px-2.5 py-1 rounded-control border border-hairline bg-surface hover:bg-surface-hover disabled:opacity-50 text-[12px] text-ink transition-colors"
        >
          <FolderOpen className="w-3 h-3 text-ink-secondary" />
          选择程序
        </button>
      )}
    </div>
  );
}
