import { useState } from "react";
import { Split } from "lucide-react";

import { api, isTauriRuntime } from "../api/tauri";
import { useAppStore } from "../stores/useAppStore";
import { StatusPill } from "./StatusPill";
import { ToggleSwitch } from "./ToggleSwitch";

const presets = [
  {
    name: "Microsoft Edge",
    key: "bypassEdge",
    files: ["msedge.exe"],
  },
  {
    name: "微信",
    key: "bypassWechat",
    files: [
      "wechat.exe",
      "weixin.exe",
      "wechatappex.exe",
      "wechatplayer.exe",
      "wechatutility.exe",
      "wechatbrowser.exe",
      "wechatocr.exe",
    ],
  },
  {
    name: "QQ",
    key: "bypassQq",
    files: [
      "qq.exe",
      "qqnt.exe",
      "qqsclauncher.exe",
      "qqprotect.exe",
      "tim.exe",
      "qqurlmgr.exe",
    ],
  },
  {
    name: "WorkBuddy",
    key: "bypassWorkbuddy",
    files: [
      "workbuddy.exe",
      "sandbox-center.exe",
      "betterleaks.exe",
      "sandbox-cli.exe",
      "editor_sdk.exe",
    ],
  },
] as const;

type PresetKey = (typeof presets)[number]["key"];

function LiveAppRoutes({
  programs,
}: {
  programs: { name: string; files: readonly string[] }[];
}) {
  const routes = useAppStore((s) => s.telemetry.appRoutes);
  const conflictTunName = useAppStore((s) => s.telemetry.conflictTunName);

  const totalTunBypassed = programs.reduce((acc, { files }) => {
    const counts = files
      .map((file) => routes?.[file.toLowerCase()])
      .filter(Boolean);
    return acc + counts.reduce((sum, c) => sum + (c.bypassedByTun ?? 0), 0);
  }, 0);

  return (
    <div className="space-y-1.5 pt-1 border-t border-hairline">
      <h3 className="text-xs font-medium text-ink">常用软件实时线路</h3>
      {programs.map(({ name, files }) => {
        const counts = files
          .map((file) => routes?.[file.toLowerCase()])
          .filter(Boolean);
        const broadband = counts.reduce((sum, c) => sum + c.broadband, 0);
        const direct = counts.reduce((sum, c) => sum + c.direct, 0);
        const proxy = counts.reduce((sum, c) => sum + c.proxy, 0);
        const tunCount = counts.reduce(
          (sum, c) => sum + (c.bypassedByTun ?? 0),
          0
        );
        const otherProxy = Math.max(0, proxy - tunCount);
        const detail = [
          (broadband + direct) > 0 && `本地直连 ${broadband + direct} 条`,
          tunCount > 0 && `被外部虚拟网卡接管 ${tunCount} 条`,
          otherProxy > 0 && `仍走代理 ${otherProxy} 条`,
        ]
          .filter(Boolean)
          .join(" · ");
        return (
          <div
            key={name}
            className="flex flex-wrap items-center justify-between gap-2 text-xs"
          >
            <span>{name}</span>
            <StatusPill
              tone={
                proxy ? "amber" : broadband || direct ? "green" : "neutral"
              }
            >
              {detail || "等待新连接"}
            </StatusPill>
          </div>
        );
      })}
      {conflictTunName && (
        <p className="text-xs text-[var(--status-amber)] leading-relaxed">
          {totalTunBypassed > 0
            ? `检测到 ${conflictTunName} 正在接管整机网络，其中 ${totalTunBypassed} 条连接绕过了系统代理；`
            : `检测到 ${conflictTunName} 正在运行，微信、QQ、WorkBuddy 等不走系统代理的连接仍可能被它接管；`}
          如需强制全部走本地宽带，请在原代理软件关闭虚拟网卡模式（保留端口），再开启左侧「电脑代理」。
        </p>
      )}
    </div>
  );
}

export function DirectWhitelistCard() {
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

  const [routeMessage, setRouteMessage] = useState("");
  const [saving, setSaving] = useState(false);

  const groupMode = useAppStore(s => s.forceTakeover.enabled && s.forceTakeover.targetKind === "app_groups");
  const enabled = settings.directAppWhitelistEnabled;
  const routeLabel = (selected: boolean) =>
    !selected
      ? "跟随默认线路"
      : running && !entryLost && !directMode
      ? "本地直连"
      : "等待应用";

  const hasSelection =
    settings.bypassEdge ||
    settings.bypassWechat ||
    settings.bypassQq ||
    settings.bypassWorkbuddy ||
    settings.customDirectProcesses.length > 0 ||
    (settings.customDirectPathRules?.length ?? 0) > 0;

  const activePresets = presets.filter((p) => settings[p.key]);

  const applyRoutes = async () => {
    if (!isTauriRuntime()) return;
    if (directMode) {
      setRouteMessage("名单已保存。请先关闭「一键直连」，再启用分流。");
      return;
    }
    try {
      applyBootstrap(await api.applyAppRoutes());
      setRouteMessage("已应用直连规则，新发起的连接将走本地宽带。");
    } catch (err) {
      setRouteMessage("名单已保存，分流未能接入：" + String(err));
    }
  };

  const activate = async () => {
    setSaving(true);
    try {
      await applyRoutes();
    } finally {
      setSaving(false);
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
      if (activateRoute) await applyRoutes();
      return true;
    } finally {
      setSaving(false);
    }
  };

  const selectPreset = (name: string, next: boolean, key: PresetKey) => {
    const patch: Partial<typeof settings> = { directAppWhitelistEnabled: true };
    if (!enabled) {
      Object.assign(patch, {
        bypassEdge: false,
        bypassWechat: false,
        bypassQq: false,
        bypassWorkbuddy: false,
        pausedDirectProcesses: [...new Set([...settings.pausedDirectProcesses, ...settings.customDirectProcesses])],
        customDirectProcesses: [],
        customDirectPathRules: [],
      });
    }
    patch[key] = next;
    return persist(
      patch,
      name + (next ? " 已设为本地直连" : " 已恢复原线路"),
      next
    );
  };

  return (
    <section className="hig-card p-4">
      <fieldset disabled={busy || saving} className="space-y-3 min-w-0">
        <div className="flex items-center justify-between gap-3">
          <div>
            <h2 className="font-semibold flex items-center gap-2 text-[15px]">
              <Split size={17} />
              常用软件走本地直连
            </h2>
            <p className="text-xs text-ink-secondary mt-1">
              开启后强制走本地宽带不走代理；其他后台程序可在左侧「后台管理」中单独设置。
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

        {groupMode && <p className="text-xs text-ink-secondary">已单独选择线路的软件组，请在「按软件组分流」处切换。</p>}
        <div className="divide-y divide-hairline">
          {presets.map(({ name, key }) => {
            const id = { bypassEdge: "edge", bypassWechat: "wechat", bypassQq: "qq", bypassWorkbuddy: "workbuddy" } as const;
            const override = groupMode && settings.familyRoutes?.[id[key]];
            const checked = override ? override === "direct" : enabled && settings[key];
            return (
              <div key={key} className="flex items-center gap-2 py-2 text-xs">
                <span className="flex-1 font-medium text-[13px] text-ink">
                  {name}
                </span>
                <span
                  className={
                    checked
                      ? "text-[var(--status-green)] font-medium"
                      : "text-ink-secondary"
                  }
                >
                  {override ? (checked ? "整组直连" : "整组代理") : routeLabel(checked)}
                </span>
                <ToggleSwitch
                  checked={checked}
                  disabled={Boolean(override)}
                  ariaLabel={name + " 本地直连"}
                  onChange={(next) => void selectPreset(name, next, key)}
                />
              </div>
            );
          })}
        </div>

        {enabled && hasSelection && (!running || entryLost) && (
          <div className="rounded-control bg-sidebar p-2.5 space-y-2">
            <p className="text-xs">
              {entryLost
                ? "Windows 代理入口已改变，部分连接可能绕过名单。"
                : "直连名单已保存，WinGate 尚未接入当前代理。"}
            </p>
            <button
              type="button"
              disabled={directMode}
              onClick={() => void activate()}
              className="rounded-control bg-accent px-3 py-1.5 text-xs text-white disabled:opacity-50"
            >
              {directMode
                ? "先关闭一键直连"
                : entryLost
                ? "重新接入当前代理"
                : "立即应用直连名单"}
            </button>
          </div>
        )}

        {enabled && activePresets.length > 0 && (
          <LiveAppRoutes programs={activePresets} />
        )}

        {enabled && settings.customDirectProcesses.length > 0 && (
          <p className="text-[11px] text-ink-secondary">
            另含「后台管理」中开启本地直连的 {settings.customDirectProcesses.length} 项后台程序（已自动隐藏明细）。
          </p>
        )}

        {isTauriRuntime() && (
          <div className="text-xs flex items-center justify-between gap-2 pt-0.5">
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
            <span className="text-ink-secondary">
              留在托盘持续分流，彻底退出自动恢复
            </span>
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
