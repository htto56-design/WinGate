import { useState } from "react";
import { X } from "lucide-react";

import type { AppFamily } from "../types";
import { useAppStore } from "../stores/useAppStore";
import {
  buildAppRouteModePatch,
  getFamilyMeta,
  mapExeToFamilyKey,
  PROXY_FAMILIES,
} from "../utils/appFamilies";
import { AppRouteInlineBadge, ExeAddBar } from "./AppRouteInlineStatus";
import { StatusPill } from "./StatusPill";
import { ToggleSwitch } from "./ToggleSwitch";

export function FamilyRoutes({ active, disabled }: { active: boolean; disabled: boolean }) {
  const settings = useAppStore((s) => s.settings);
  const routes = settings.familyRoutes;
  const save = useAppStore((s) => s.updateSettings);
  const [saving, setSaving] = useState(false);

  const setProxyToggle = async (targetKey: AppFamily, nextProxy: boolean) => {
    setSaving(true);
    try {
      const { patch, label } = buildAppRouteModePatch(
        settings,
        targetKey,
        nextProxy ? "proxy" : "default"
      );
      const notice = nextProxy
        ? active
          ? `${label} 已设为强制走代理`
          : `${label} 已加入强制代理名单`
        : `${label} 已取消强制代理`;
      return await save(patch, notice);
    } finally {
      setSaving(false);
    }
  };

  const addCustomProxyExe = async (exeName: string): Promise<boolean> => {
    const mapped = mapExeToFamilyKey(exeName);
    return setProxyToggle(mapped, true);
  };

  const customProxyKeys = (Object.keys(routes) as AppFamily[]).filter((key) => {
    if (routes[key] !== "proxy") return false;
    return key !== "openai" && key !== "chrome" && key !== "antigravity";
  });

  const totalCount = PROXY_FAMILIES.length + customProxyKeys.length;

  return (
    <section className="space-y-1.5 pt-2 border-t border-hairline">
      <div className="flex items-center justify-between gap-2 flex-wrap">
        <h3 className="text-[12.5px] font-semibold text-ink">
          强制走代理名单（{totalCount} · 可上下滑动）
        </h3>
        {!active && (
          <StatusPill tone="amber" className="text-[10.5px] px-2 py-0.5">
            点右上角「开启强制代理」生效
          </StatusPill>
        )}
      </div>

      {/* 默认 3 行高度窗口，支持滑动浏览 */}
      <div className="max-h-[144px] overflow-y-auto overscroll-contain divide-y divide-hairline pr-1">
        {PROXY_FAMILIES.map(({ id, name, members, files }) => {
          const checked = routes?.[id] === "proxy";
          return (
            <div key={id} className="flex items-center justify-between gap-2 py-1.5">
              <div className="min-w-0 flex-1">
                <div className="flex items-center gap-1.5 flex-wrap">
                  <span className="text-[12.5px] font-medium text-ink">{name}</span>
                  <AppRouteInlineBadge files={files} preferProxyLabel />
                </div>
                <p className="text-[10.5px] text-ink-secondary truncate">{members}</p>
              </div>
              <ToggleSwitch
                checked={checked}
                disabled={saving || disabled}
                ariaLabel={`${name} 强制走代理`}
                onChange={(next) => void setProxyToggle(id, next)}
              />
            </div>
          );
        })}

        {customProxyKeys.map((key) => {
          const meta = getFamilyMeta(key);
          const label = meta?.name ?? key;
          const files = meta?.files ?? [key];
          return (
            <div key={key} className="flex items-center justify-between gap-2 py-1.5">
              <div className="min-w-0 flex-1 flex items-center gap-1.5 flex-wrap">
                <span className="text-[12.5px] font-medium text-ink truncate">{label}</span>
                <AppRouteInlineBadge files={files} preferProxyLabel />
                <StatusPill tone="blue" className="text-[10px] px-1.5 py-0.5">
                  自定义代理
                </StatusPill>
              </div>
              <div className="flex items-center gap-1.5 shrink-0">
                <ToggleSwitch
                  checked
                  disabled={saving || disabled}
                  ariaLabel={`${label} 强制走代理`}
                  onChange={() => void setProxyToggle(key, false)}
                />
                <button
                  type="button"
                  disabled={saving || disabled}
                  onClick={() => void setProxyToggle(key, false)}
                  title={`移出 ${label}`}
                  aria-label={`移出 ${label}`}
                  className="p-1 rounded-[6px] text-ink-secondary hover:text-[var(--status-red)] hover:bg-[var(--status-red-soft)] transition-colors"
                >
                  <X className="w-3.5 h-3.5" />
                </button>
              </div>
            </div>
          );
        })}
      </div>

      <ExeAddBar
        placeholder="添加要强制走代理的程序，如 cursor.exe"
        addLabel="加代理"
        disabled={saving || disabled}
        onAddExe={addCustomProxyExe}
      />
    </section>
  );
}
