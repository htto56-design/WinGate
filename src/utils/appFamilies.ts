import type { AppFamily, AppRouteMode, AppSettings } from "../types";

export interface ProxyFamilySpec {
  id: "openai" | "chrome" | "antigravity";
  name: string;
  members: string;
  files: readonly string[];
}

export type DirectBoolPresetKey =
  | "bypassEdge"
  | "bypassWechat"
  | "bypassQq"
  | "bypassWorkbuddy";

export interface DirectPresetSpec {
  familyId: "edge" | "wechat" | "qq" | "workbuddy" | "wps" | "doubao" | "doubaowork" | "qoder";
  name: string;
  kind: "bool" | "family";
  key?: DirectBoolPresetKey;
  files: readonly string[];
}

export const WPS_EXES: readonly string[] = [
  "wps.exe",
  "et.exe",
  "wpp.exe",
  "wpspdf.exe",
  "wpscloudsvr.exe",
  "promecefpluginhost.exe",
  "wpscenter.exe",
  "wpsupdate.exe",
  "wpsnotify.exe",
  "ksolaunch.exe",
  "ksomisc.exe",
  "kprometask.exe",
  "ktask.exe",
  "wpscloudlaunch.exe",
  "wpsbox.exe",
  "wpsdrive.exe",
  "wpsrender.exe",
  "qingbangong.exe",
  "kdocs.exe",
];

export const PROXY_FAMILIES: readonly ProxyFamilySpec[] = [
  {
    id: "openai",
    name: "ChatGPT 与 Codex",
    members: "桌面端、Codex 命令行、沙盒服务与内置 Node",
    files: [
      "ChatGPT.exe",
      "codex.exe",
      "codex-app-server.exe",
      "codex-code-mode-host.exe",
      "codex-computer-use-swift.exe",
      "codex-windows-sandbox-service.exe",
      "codex-command-runner.exe",
      "node_repl.exe",
    ],
  },
  {
    id: "chrome",
    name: "Google Chrome",
    members: "Chrome 主程序及安装目录 Helper/更新组件",
    files: ["chrome.exe", "chrome_proxy.exe", "chrome_pwa_launcher.exe"],
  },
  {
    id: "antigravity",
    name: "Antigravity",
    members: "主程序、language_server 与 .gemini 插件工具",
    files: ["Antigravity.exe", "language_server.exe"],
  },
];

export const DIRECT_PRESETS: readonly DirectPresetSpec[] = [
  {
    familyId: "edge",
    name: "Microsoft Edge",
    kind: "bool",
    key: "bypassEdge",
    files: [
      "msedge.exe",
      "msedge_proxy.exe",
      "msedge_pwa_launcher.exe",
      "pwahelper.exe",
      "microsoftedgeupdate.exe",
    ],
  },
  {
    familyId: "wechat",
    name: "微信",
    kind: "bool",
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
    familyId: "qq",
    name: "QQ 与 TIM",
    kind: "bool",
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
    familyId: "workbuddy",
    name: "WorkBuddy",
    kind: "bool",
    key: "bypassWorkbuddy",
    files: [
      "workbuddy.exe",
      "workbuddyai.exe",
      "workbuddy-editor-sdk-supervisor.exe",
      "workbuddysharetarget.exe",
      "sandbox-center.exe",
      "betterleaks.exe",
      "sandbox-cli.exe",
      "editor_sdk.exe",
    ],
  },
  {
    familyId: "wps",
    name: "WPS Office（含延伸组件）",
    kind: "family",
    files: WPS_EXES,
  },
  {
    familyId: "doubao",
    name: "豆包",
    kind: "family",
    files: [
      "doubao.exe",
      "doubao_proxy.exe",
      "doubao_browser_proxy.exe",
      "doubaolinkrouter.exe",
    ],
  },
  {
    familyId: "doubaowork",
    name: "豆包工作 (DoubaoWork)",
    kind: "family",
    files: [
      "doubaowork.exe",
      "doubaowork_proxy.exe",
      "doubaowork_browser_proxy.exe",
    ],
  },
  {
    familyId: "qoder",
    name: "Qoder",
    kind: "family",
    files: [
      "qoder.exe",
      "qoder cn.exe",
      "qoder launcher.exe",
      "qoder cn launcher.exe",
      "qoderpluginjob.exe",
      "qodercomputeruse.exe",
      "qoder-fast-update-trust.exe",
      "appshot_bare_modifier_monitor.exe",
      "qmind-context-hook.exe",
      "qoder-context-hook.exe",
    ],
  },
];

const PROTECTED_ROUTE_EXES = new Set([
  "wingate.exe",
  "mihomo.exe",
  "xray.exe",
  "v2ray.exe",
  "v2rayn.exe",
  "sing-box.exe",
  "clash.exe",
  "clash-verge.exe",
  "system",
  "svchost.exe",
]);

export function isProtectedRouteExe(exeName: string): boolean {
  const lower = exeName.trim().toLowerCase();
  return !lower.endsWith(".exe") || PROTECTED_ROUTE_EXES.has(lower);
}

/** 将单个 EXE 进程名归并至所属内置家族键（若无所属家族则保留小写 .exe） */
export function mapExeToFamilyKey(exeName: string): AppFamily {
  const lower = exeName.trim().toLowerCase();
  for (const pf of PROXY_FAMILIES) {
    if (pf.files.some((f) => f.toLowerCase() === lower) || (pf.id === "openai" && lower.startsWith("codex"))) {
      return pf.id;
    }
  }
  for (const df of DIRECT_PRESETS) {
    if (df.files.some((f) => f.toLowerCase() === lower)) {
      return df.familyId;
    }
  }
  return lower as `${string}.exe`;
}

export function getFamilyMeta(key: AppFamily): { name: string; files: readonly string[] } | null {
  const proxySpec = PROXY_FAMILIES.find((f) => f.id === key);
  if (proxySpec) {
    return { name: proxySpec.name, files: proxySpec.files };
  }
  const directSpec = DIRECT_PRESETS.find((f) => f.familyId === key);
  if (directSpec) {
    return { name: directSpec.name, files: directSpec.files };
  }
  return null;
}

/** 解析任意程序当前在设置中的分流策略（强制本地 / 强制代理 / 不管） */
export function resolveAppRouteMode(
  exeName: string,
  settings: AppSettings
): AppRouteMode {
  const lower = exeName.trim().toLowerCase();
  const mapped = mapExeToFamilyKey(lower);
  const familyRoute = settings.familyRoutes?.[mapped];
  if (familyRoute === "proxy") {
    return "proxy";
  }
  if (familyRoute === "direct") {
    return settings.directAppWhitelistEnabled ? "direct" : "default";
  }
  const directSpec = DIRECT_PRESETS.find((d) => d.familyId === mapped);
  if (directSpec?.kind === "bool" && directSpec.key) {
    return settings.directAppWhitelistEnabled && settings[directSpec.key]
      ? "direct"
      : "default";
  }
  if (
    settings.directAppWhitelistEnabled &&
    settings.customDirectProcesses.some((p) => p.toLowerCase() === lower)
  ) {
    return "direct";
  }
  return "default";
}

/** 根据目标分流模式生成无冲突、单源事实的 AppSettings 补丁 */
export function buildAppRouteModePatch(
  settings: AppSettings,
  exeName: string,
  mode: AppRouteMode,
  displayLabel?: string
): { patch: Partial<AppSettings>; label: string } {
  const lower = exeName.trim().toLowerCase();
  const mapped = mapExeToFamilyKey(lower);
  const directSpec = DIRECT_PRESETS.find((d) => d.familyId === mapped);
  const label = getFamilyMeta(mapped)?.name || displayLabel || lower;

  const nextRoutes = { ...settings.familyRoutes };
  const stripExeFromCustom = (list: string[]) =>
    list.filter((p) => p.toLowerCase() !== lower);

  const patch: Partial<AppSettings> = {};

  if (mode === "proxy") {
    nextRoutes[mapped] = "proxy";
    patch.familyRoutes = nextRoutes;
    if (directSpec?.kind === "bool" && directSpec.key) {
      patch[directSpec.key] = false;
    }
    if (mapped === lower) {
      patch.customDirectProcesses = stripExeFromCustom(settings.customDirectProcesses);
      patch.pausedDirectProcesses = stripExeFromCustom(settings.pausedDirectProcesses);
    }
    return { patch, label };
  }

  if (mode === "direct") {
    if (!settings.directAppWhitelistEnabled) {
      patch.directAppWhitelistEnabled = true;
      patch.bypassEdge = false;
      patch.bypassWechat = false;
      patch.bypassQq = false;
      patch.bypassWorkbuddy = false;
      patch.pausedDirectProcesses = [
        ...new Set([...settings.pausedDirectProcesses, ...settings.customDirectProcesses]),
      ];
      patch.customDirectProcesses = [];
      patch.customDirectPathRules = [];
    }

    if (directSpec?.kind === "bool" && directSpec.key) {
      delete nextRoutes[mapped];
      patch.familyRoutes = nextRoutes;
      patch[directSpec.key] = true;
    } else if (directSpec || mapped !== lower) {
      nextRoutes[mapped] = "direct";
      patch.familyRoutes = nextRoutes;
    } else {
      delete nextRoutes[mapped];
      patch.familyRoutes = nextRoutes;
      const baseCustom = patch.customDirectProcesses ?? settings.customDirectProcesses;
      const basePaused = patch.pausedDirectProcesses ?? settings.pausedDirectProcesses;
      patch.customDirectProcesses = [...stripExeFromCustom(baseCustom), lower];
      patch.pausedDirectProcesses = stripExeFromCustom(basePaused);
    }
    return { patch, label };
  }

  // mode === "default"（不管 / 还原默认）
  delete nextRoutes[mapped];
  patch.familyRoutes = nextRoutes;
  if (directSpec?.kind === "bool" && directSpec.key) {
    patch[directSpec.key] = false;
  }
  patch.customDirectProcesses = stripExeFromCustom(settings.customDirectProcesses);
  patch.pausedDirectProcesses = stripExeFromCustom(settings.pausedDirectProcesses);
  return { patch, label };
}
