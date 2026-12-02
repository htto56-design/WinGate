import { useState } from "react";
import { ArrowUpRight, Split, X } from "lucide-react";

import { api, isTauriRuntime } from "../api/tauri";
import { useAppStore } from "../stores/useAppStore";
import {
  buildAppRouteModePatch,
  DIRECT_PRESETS,
  type DirectPresetSpec,
  mapExeToFamilyKey,
  WPS_EXES,
} from "../utils/appFamilies";
import { AppRouteInlineBadge, ExeAddBar } from "./AppRouteInlineStatus";
import { ToggleSwitch } from "./ToggleSwitch";

export function DirectWhitelistCard({ onHome = false }: { onHome?: boolean }) {
  const settings = useAppStore((s) => s.settings);
  const running = useAppStore((s) => s.gateway.enabled);
  const busy = useAppStore(
    (s) =>
      s.loading.bootstrapping ||
      s.loading.togglingTakeover ||
      s.loading.togglingDirect ||
      s.loading.togglingGateway
  );
  const directMode = useAppStore((s) => s.gateway.directMode);
  const entryLost = useAppStore((s) => s.telemetry.appEntryLost);
  const applyBootstrap = useAppStore((s) => s.applyBootstrap);
  const save = useAppStore((s) => s.updateSettings);
  const setNavTab = useAppStore((s) => s.setNavTab);

  const [routeMessage, setRouteMessage] = useState("");
  const [saving, setSaving] = useState(false);

  const enabled = settings.directAppWhitelistEnabled;

  const isPresetChecked = (preset: DirectPresetSpec): boolean => {
    if (settings.familyRoutes?.[preset.familyId] === "proxy") {
      return false;
    }
    if (preset.kind === "family") {
      return enabled && settings.familyRoutes?.[preset.familyId] === "direct";
    }
    return enabled && Boolean(preset.key && settings[preset.key]);
  };

  const hasSelection =
    DIRECT_PRESETS.some(isPresetChecked) ||
    settings.customDirectProcesses.length > 0 ||
    (settings.customDirectPathRules?.length ?? 0) > 0;

  const applyRoutes = async () => {
    if (!isTauriRuntime()) return;
    if (directMode) {
      setRouteMessage("名单已保存。请先关闭「一键直连」，再启用分流。");
      return;
    }
    try {
      applyBootstrap(await api.applyAppRoutes());
      setRouteMessage("已应用直连规则，新连接将直接走本地宽带。");
    } catch (err) {
      setRouteMessage("名单已保存：" + String(err));
    }
  };

  const persist = async (
    patch: Partial<typeof settings>,
    notice: string,
    activateRoute = false
  ) => {
    setSaving(true);
    setRouteMessage("");
    try {
      if (!(await save(patch, notice))) return false;
      if (activateRoute && !running) await applyRoutes();
      return true;
    } finally {
      setSaving(false);
    }
  };

  const togglePreset = (preset: DirectPresetSpec, next: boolean) => {
    const { patch } = buildAppRouteModePatch(
      settings,
      preset.familyId,
      next ? "direct" : "default",
      preset.name
    );
    return persist(
      patch,
      preset.name + (next ? " 已设为本地直连" : " 已取消本地直连"),
      next
    );
  };

  const toggleCustomDirect = (exeName: string, nextOn: boolean) => {
    const lower = exeName.toLowerCase();
    if (nextOn) {
      const { patch } = buildAppRouteModePatch(settings, lower, "direct", exeName);
      return persist(patch, `${exeName} 已设为本地直连`, true);
    }
    const nextCustom = settings.customDirectProcesses.filter(
      (p) => p.toLowerCase() !== lower
    );
    const nextPaused = [
      ...settings.pausedDirectProcesses.filter((p) => p.toLowerCase() !== lower),
      exeName,
    ];
    return persist(
      {
        customDirectProcesses: nextCustom,
        pausedDirectProcesses: nextPaused,
      },
      `${exeName} 已暂停本地直连`
    );
  };

  const removeCustomDirect = (exeName: string) => {
    const lower = exeName.toLowerCase();
    return persist(
      {
        customDirectProcesses: settings.customDirectProcesses.filter(
          (p) => p.toLowerCase() !== lower
        ),
        pausedDirectProcesses: settings.pausedDirectProcesses.filter(
          (p) => p.toLowerCase() !== lower
        ),
      },
      `已移出 ${exeName}`
    );
  };

  const addCustomDirectExe = async (exeName: string): Promise<boolean> => {
    const lower = exeName.toLowerCase();
    const mapped = mapExeToFamilyKey(lower);
    const preset = DIRECT_PRESETS.find((p) => p.familyId === mapped);
    if (preset) {
      return togglePreset(preset, true);
    }
    if (WPS_EXES.includes(lower)) {
      const wpsPreset = DIRECT_PRESETS.find((p) => p.familyId === "wps")!;
      return togglePreset(wpsPreset, true);
    }
    return toggleCustomDirect(lower, true);
  };

  const customItems: Array<{ name: string; active: boolean }> = [
    ...settings.customDirectProcesses.map((name) => ({ name, active: true })),
    ...settings.pausedDirectProcesses
      .filter(
        (paused) =>
          !settings.customDirectProcesses.some(
            (active) => active.toLowerCase() === paused.toLowerCase()
          )
      )
      .map((name) => ({ name, active: false })),
  ];

  return (
    <section className="hig-card p-3.5">
      <fieldset disabled={busy || saving} className="space-y-2 min-w-0">
        <div className="flex items-start justify-between gap-2.5">
          <div className="min-w-0">
            <h2 className="font-semibold flex items-center gap-1.5 text-[15px]">
              <Split size={16} />
              常用软件走本地直连
            </h2>
            <p className="text-[11.5px] text-ink-secondary mt-0.5 leading-snug">
              强制走本地宽带不经代理，每行紧跟实时连接状态。
            </p>
          </div>
          <ToggleSwitch
            checked={enabled}
            onChange={(next) =>
              void persist(
                { directAppWhitelistEnabled: next },
                next ? "已启用常用软件直连" : "已关闭软件直连",
                next && hasSelection
              )
            }
            ariaLabel="启用直连软件规则"
          />
        </div>

        {/* 首页只保留这 8 个常用直连软件，支持定高滚动避免堆积占版 */}
        <div
          className={`divide-y divide-hairline ${
            onHome ? "max-h-[282px] overflow-y-auto overscroll-contain pr-1" : ""
          }`}
        >
          {DIRECT_PRESETS.map((preset) => (
            <div
              key={preset.familyId}
              className="flex items-center justify-between gap-2 py-1.5 text-xs"
            >
              <div className="min-w-0 flex-1 flex items-center gap-1.5 flex-wrap">
                <span className="font-medium text-[12.5px] text-ink">
                  {preset.name}
                </span>
                <AppRouteInlineBadge files={preset.files} />
              </div>
              <ToggleSwitch
                checked={isPresetChecked(preset)}
                ariaLabel={preset.name + " 本地直连"}
                onChange={(next) => void togglePreset(preset, next)}
              />
            </div>
          ))}
        </div>

        {/* 非首页（「直连软件」专页）完整保留自定义直连列表与添加控件 */}
        {!onHome && customItems.length > 0 && (
          <div className="pt-1.5 border-t border-hairline max-h-[200px] overflow-y-auto overscroll-contain divide-y divide-hairline">
            {customItems.map(({ name, active }) => (
              <div
                key={name}
                className="flex items-center justify-between gap-2 py-1.5 text-xs"
              >
                <div className="min-w-0 flex-1 flex items-center gap-1.5 flex-wrap">
                  <span className="font-medium text-[12.5px] text-ink truncate">
                    {name}
                  </span>
                  <AppRouteInlineBadge files={[name]} />
                </div>
                <div className="flex items-center gap-1.5 shrink-0">
                  <ToggleSwitch
                    checked={enabled && active}
                    ariaLabel={`${name} 本地直连`}
                    onChange={(next) => void toggleCustomDirect(name, next)}
                  />
                  <button
                    type="button"
                    onClick={() => void removeCustomDirect(name)}
                    title={`移出 ${name}`}
                    aria-label={`移出 ${name}`}
                    className="p-1 rounded-[6px] text-ink-secondary hover:text-[var(--status-red)] hover:bg-[var(--status-red-soft)] transition-colors"
                  >
                    <X className="w-3.5 h-3.5" />
                  </button>
                </div>
              </div>
            ))}
          </div>
        )}

        {!onHome && (
          <ExeAddBar
            placeholder="输入要走本地直连的程序，如 steam.exe"
            addLabel="加直连"
            disabled={busy || saving}
            onAddExe={addCustomDirectExe}
          />
        )}

        {enabled && hasSelection && (!running || entryLost) && (
          <div className="rounded-control bg-sidebar px-3 py-1.5 flex items-center justify-between gap-2 flex-wrap">
            <span className="text-[11.5px] text-ink-secondary">
              {entryLost
                ? "Windows 代理入口变化，点此重新接管分流"
                : "直连名单已保存，点右侧立即应用"}
            </span>
            <button
              type="button"
              disabled={directMode}
              onClick={() => void applyRoutes()}
              className="rounded-control bg-accent px-2.5 py-1 text-[11.5px] text-white disabled:opacity-50"
            >
              {directMode
                ? "先关一键直连"
                : entryLost
                ? "重新接入"
                : "立即应用直连"}
            </button>
          </div>
        )}

        {isTauriRuntime() && (
          <div className="text-[11.5px] flex items-center justify-between gap-2 pt-1.5 border-t border-hairline/70 flex-wrap">
            <button
              type="button"
              className="text-accent underline"
              onClick={() =>
                void api
                  .openEdgeIpCheck()
                  .catch((e) => setRouteMessage(String(e)))
              }
            >
              用 Edge 验证出口 IP
            </button>
            <button
              type="button"
              onClick={() => setNavTab(customItems.length > 0 ? "bypass" : "devices")}
              className="inline-flex items-center gap-0.5 text-ink-secondary hover:text-ink transition-colors"
            >
              {customItems.length > 0
                ? `另有 ${customItems.length} 项后台自定义规则`
                : "在「流量明细」精细调整单个程序"}
              <ArrowUpRight className="w-3 h-3" />
            </button>
          </div>
        )}

        {routeMessage && (
          <p role="status" className="text-xs text-ink-secondary">
            {routeMessage}
          </p>
        )}
      </fieldset>
    </section>
  );
}
