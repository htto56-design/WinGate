import { create } from "zustand";

import { api, isTauriRuntime } from "../api/tauri";
import { buildAppRouteModePatch } from "../utils/appFamilies";
import { runWebRtcLeakTest } from "../utils/webrtcCheck";
import type {
  AppRouteMode,
  AppSettings,
  BackgroundScanReport,
  BackgroundProcessItem,
  BootstrapPayload,
  ForceTakeoverStatus,
  GatewayMode,
  GatewaySnapshot,
  InspectorTarget,
  NavTab,
  NetworkEnvironmentReport,
  PersonalRule,
  ProxyOverview,
  RescueReport,
  SubscriptionItem,
  TelemetrySnapshot,
  TerminateGroupResult,
  ThemeMode,
  ToastItem,
  WebRtcLeakResult,
  WidgetsUninstallResult,
} from "../types";

const defaultSettings: AppSettings = {
  autoStart: true,
  minimizeToTray: true,
  theme: "system",
  mixedPort: 7897,
  autoUpdateSubscriptions: true,
  monitorLocalWhenPaused: true,
  directAppWhitelistEnabled: true,
  bypassWechat: true,
  bypassQq: true,
  bypassEdge: true,
  bypassWorkbuddy: true,
  customDirectProcesses: [],
  customDirectPathRules: [],
  pausedDirectProcesses: [],
  familyRoutes: {
    openai: "proxy",
    chrome: "proxy",
    antigravity: "proxy",
    doubao: "direct",
    doubaowork: "direct",
    qoder: "direct",
  },
};

const defaultGateway: GatewaySnapshot = {
  recoveryNotice: null,
  directMode: false,
  status: "paused",
  enabled: false,
  mode: "smart",
  activeSubscriptionId: null,
  activeNodeName: "",
  activeNodeLatencyMs: null,
  mixedPort: 7897,
  coreVersion: "",
  lastError: null,
  uncleanExitDetected: false,
  isAdmin: null,
};

const defaultTelemetry: TelemetrySnapshot = {
  appRoutes: {},
  appEntryLost: false,
  downBps: 0,
  upBps: 0,
  proxyBps: 0,
  directBps: 0,
  proxyDownBps: 0,
  proxyUpBps: 0,
  directDownBps: 0,
  directUpBps: 0,
  proxyApps: [],
  directApps: [],
  todayTotalBytes: 0,
  todayDownBytes: 0,
  todayUpBytes: 0,
  activeConnections: 0,
  activeAdapterName: "",
  monitoringLocal: true,
  history: Array.from({ length: 60 }, (_, idx) => ({
    timestamp: Math.floor(Date.now() / 1000) - (59 - idx),
    proxyBps: 0,
    directBps: 0,
    downBps: 0,
    upBps: 0,
  })),
  recentDomains: [],
  adapters: [],
  topProcesses: [],
  dailyHistory: [],
  channels: [],
  liveFlows: [],
  openPorts: [],
};

const defaultProxies: ProxyOverview = {
  primaryGroup: "",
  selectedNode: "",
  selectedLatencyMs: null,
  scenes: [],
  nodes: [],
};

const defaultForceTakeover: ForceTakeoverStatus = {
  enabled: false,
  targetKind: "app_groups",
  targetPort: 10808,
  targetProtocol: "auto",
  targetLabel: "未开启",
  adapterName: "WinGateTakeover",
  physicalInterface: "",
  detectedPorts: [],
  conflictAdapter: null,
  wingateTunActive: false,
  conflictAdapterOwner: null,
};

export function applyThemeToDocument(theme: ThemeMode) {
  if (typeof window === "undefined") return;
  const resolved =
    theme === "system"
      ? window.matchMedia("(prefers-color-scheme: dark)").matches
        ? "dark"
        : "light"
      : theme;
  document.documentElement.setAttribute("data-theme", resolved);
}

interface LoadingFlags {
  bootstrapping: boolean;
  togglingGateway: boolean;
  togglingDirect: boolean;
  togglingHomeTun: boolean;
  switchingMode: boolean;
  importingSub: boolean;
  refreshingSubId: string | null;
  testingAll: boolean;
  testingNodeName: string | null;
  autoFastest: boolean;
  rescuing: boolean;
  inspectingEnv: boolean;
  refreshingPorts: boolean;
  togglingTakeover: boolean;
  scanningBackground: boolean;
  terminatingGroupId: string | null;
  togglingGroupDirectId: string | null;
  uninstallingWidgets: boolean;
}

interface AppStoreState {
  navTab: NavTab;
  inspector: InspectorTarget;
  subModalOpen: boolean;
  subModalInitialTab: "link" | "qr";

  gateway: GatewaySnapshot;
  settings: AppSettings;
  subscriptions: SubscriptionItem[];
  proxies: ProxyOverview;
  rules: PersonalRule[];
  telemetry: TelemetrySnapshot;
  rescueReport: RescueReport | null;
  envReport: NetworkEnvironmentReport | null;
  webrtcReport: WebRtcLeakResult | null;
  forceTakeover: ForceTakeoverStatus;

  loading: LoadingFlags;
  toasts: ToastItem[];
  backgroundScan: BackgroundScanReport | null;
  lastTerminateResult: TerminateGroupResult | null;

  setNavTab: (tab: NavTab) => void;
  setInspector: (target: InspectorTarget) => void;
  setSubModalOpen: (open: boolean, initialTab?: "link" | "qr") => void;
  pushToast: (tone: ToastItem["tone"], message: string) => void;
  dismissToast: (id: string) => void;

  applyBootstrap: (payload: BootstrapPayload) => void;
  initApp: (signal: AbortSignal) => Promise<void>;
  quitAllProcesses: () => Promise<void>;

  toggleDirect: (enabled: boolean, restorePrevious?: boolean) => Promise<boolean>;
  toggleGateway: (enabled: boolean) => Promise<void>;
  setGatewayMode: (mode: GatewayMode) => Promise<void>;
  importSubscription: (name: string, url: string) => Promise<boolean>;
  refreshSubscription: (id: string) => Promise<void>;
  selectSubscription: (id: string) => Promise<void>;
  deleteSubscription: (id: string) => Promise<void>;
  setSubscriptionAutoUpdate: (id: string, autoUpdate: boolean) => Promise<void>;

  testAllProxies: () => Promise<void>;
  testSingleProxy: (node: string) => Promise<void>;
  selectProxy: (group: string, node: string) => Promise<void>;
  selectFastestProxy: () => Promise<void>;

  runNetworkRescue: () => Promise<void>;
  runFullEnvCheck: () => Promise<void>;
  refreshOpenPorts: () => Promise<void>;
  refreshForceTakeover: () => Promise<void>;
  toggleForceTakeover: (params: {
    enabled: boolean;
    targetKind?: string;
    targetPort?: number;
    targetProtocol?: string;
  }) => Promise<boolean>;
  applyProxyRoutes: (targetPort?: number) => Promise<boolean>;
  dismissCrashBanner: () => Promise<void>;
  scanBackgroundProcesses: (silent?: boolean) => Promise<void>;
  terminateBackgroundGroup: (
    groupId: string,
    processes: BackgroundProcessItem[],
    exeNames: string[]
  ) => Promise<TerminateGroupResult | null>;
  clearTerminateResult: () => void;
  setBackgroundGroupDirect: (
    groupId: string,
    exeNames: string[],
    pathRules: string[],
    enabled: boolean
  ) => Promise<boolean>;
  uninstallWindowsWidgets: () => Promise<WidgetsUninstallResult | null>;
  updateSettings: (
    patch: Partial<AppSettings>,
    toastMessage?: string
  ) => Promise<boolean>;
  setHomeTun: (enabled: boolean) => Promise<boolean>;
  setAppRouteMode: (
    exeName: string,
    mode: AppRouteMode,
    displayLabel?: string
  ) => Promise<boolean>;
}

export const useAppStore = create<AppStoreState>((set, get) => ({
  navTab: "home",
  inspector: null,
  subModalOpen: false,
  subModalInitialTab: "link",

  gateway: defaultGateway,
  settings: defaultSettings,
  subscriptions: [],
  proxies: defaultProxies,
  rules: [],
  telemetry: defaultTelemetry,
  rescueReport: null,
  envReport: null,
  webrtcReport: null,
  forceTakeover: defaultForceTakeover,

  loading: {
    bootstrapping: true,
    togglingGateway: false,
    togglingDirect: false,
    togglingHomeTun: false,
    switchingMode: false,
    importingSub: false,
    refreshingSubId: null,
    testingAll: false,
    testingNodeName: null,
    autoFastest: false,
    rescuing: false,
    inspectingEnv: false,
    refreshingPorts: false,
    togglingTakeover: false,
    scanningBackground: false,
    terminatingGroupId: null,
    togglingGroupDirectId: null,
    uninstallingWidgets: false,
  },
  toasts: [],
  backgroundScan: null,
  lastTerminateResult: null,

  setNavTab: (tab) => set({ navTab: tab, inspector: null }),
  setInspector: (target) => set({ inspector: target }),
  setSubModalOpen: (open, initialTab) =>
    set((s) => ({
      subModalOpen: open,
      subModalInitialTab: initialTab ?? (open ? "link" : s.subModalInitialTab),
    })),

  pushToast: (tone, message) => {
    const id = `${Date.now()}-${Math.random().toString(36).slice(2, 7)}`;
    set((s) => ({ toasts: [...s.toasts.slice(-2), { id, tone, message }] }));
    window.setTimeout(() => {
      set((s) => ({ toasts: s.toasts.filter((t) => t.id !== id) }));
    }, 3400);
  },

  dismissToast: (id) =>
    set((s) => ({ toasts: s.toasts.filter((t) => t.id !== id) })),

  applyBootstrap: (payload) => {
    const mergedSettings: AppSettings = {
      ...defaultSettings,
      ...payload.settings,
      customDirectProcesses: payload.settings.customDirectProcesses ?? [],
      customDirectPathRules: payload.settings.customDirectPathRules ?? [],
    };
    applyThemeToDocument(mergedSettings.theme);
    set({
      gateway: { ...defaultGateway, ...payload.gateway },
      settings: mergedSettings,
      subscriptions: payload.subscriptions,
      proxies: payload.proxies,
      rules: payload.rules,
      telemetry: payload.telemetry,
      forceTakeover: payload.forceTakeover ?? defaultForceTakeover,
    });
  },

  initApp: async (signal) => {
    if (signal.aborted) return;
    applyThemeToDocument(get().settings.theme);
    const mediaQuery = window.matchMedia("(prefers-color-scheme: dark)");
    const onSystemThemeChange = () => {
      if (get().settings.theme === "system") {
        applyThemeToDocument("system");
      }
    };
    mediaQuery.addEventListener("change", onSystemThemeChange, { signal });

    if (!isTauriRuntime()) {
      set((s) => ({ loading: { ...s.loading, bootstrapping: false } }));
      return;
    }

    // 先注册事件监听（各自独立，互不影响），再拉取初始状态
    let lastTelemetryAt = 0;
    const safeListen = async (
      fn: () => Promise<() => void>
    ): Promise<void> => {
      try {
        const unlisten = await fn();
        if (signal.aborted) unlisten();
        else signal.addEventListener("abort", unlisten, { once: true });
      } catch {
        // 事件不可用时仍可加载初始状态。
      }
    };

    await Promise.all([
      safeListen(() => api.onTelemetry((snap) => {
        if (signal.aborted) return;
        lastTelemetryAt = Date.now();
        set({ telemetry: snap });
      })),
      safeListen(() => api.onStateChanged((gw) => {
        if (!signal.aborted) {
          set({ gateway: { ...defaultGateway, ...gw } });
          void get().refreshForceTakeover();
        }
      })),
      safeListen(() => api.onExitError(message => {
        if (!signal.aborted) get().pushToast("error", message);
      })),
      safeListen(() => api.onRescueDone((report) => {
        if (signal.aborted) return;
        set({ rescueReport: report });
        get().pushToast(report.success ? "success" : "warning", report.summary);
      })),
    ]);
    if (signal.aborted) return;

    try {
      const data = await api.bootstrap();
      if (!signal.aborted) get().applyBootstrap(data);
    } catch (err) {
      if (!signal.aborted) get().pushToast("error", `加载状态失败：${String(err)}`);
    } finally {
      if (!signal.aborted) set((s) => ({ loading: { ...s.loading, bootstrapping: false } }));
    }
    if (signal.aborted) return;

    // 兜底：若 3 秒内没收到后台推送，主动拉取一次最新监控数据，保证实时监控永不停住
    let polling = false;
    const pollTimer = window.setInterval(() => {
      if (polling || document.visibilityState !== "visible") return;
      if (Date.now() - lastTelemetryAt < 3000) return;
      polling = true;
      api
        .telemetrySnapshot()
        .then((snap) => {
          if (!signal.aborted && Date.now() - lastTelemetryAt >= 3000) {
            set({ telemetry: snap });
          }
        })
        .catch(() => {})
        .finally(() => {
          polling = false;
        });
    }, 2500);

    signal.addEventListener("abort", () => window.clearInterval(pollTimer), { once: true });
  },

  quitAllProcesses: async () => {
    if (!isTauriRuntime()) return;
    try {
      await api.quitAll();
    } catch (err) {
      get().pushToast("error", String(err));
    }
  },

  toggleDirect: async (enabled, restorePrevious = true) => {
    if (get().loading.togglingDirect) return false;
    set((s) => ({ loading: { ...s.loading, togglingDirect: true } }));
    try {
      get().applyBootstrap(await api.directToggle(enabled, restorePrevious));
      get().pushToast("success", enabled ? "已暂停 WinGate，Windows 已切换到直连" : restorePrevious ? "已恢复切换前的代理设置" : "已保留当前网络，可重新选择代理线路");
      return true;
    } catch (err) {
      try { get().applyBootstrap(await api.bootstrap()); } catch { /* Keep the last snapshot. */ }
      get().pushToast("error", String(err));
      return false;
    } finally {
      set((s) => ({ loading: { ...s.loading, togglingDirect: false } }));
    }
  },

  toggleGateway: async (enabled) => {
    set((s) => ({ loading: { ...s.loading, togglingGateway: true } }));
    try {
      const gw = await api.gatewayToggle(enabled);
      set({ gateway: { ...defaultGateway, ...gw } });
      const data = await api.bootstrap();
      get().applyBootstrap(data);
      get().pushToast(
        "success",
        enabled ? "订阅代理已开启" : "已暂停 WinGate 代理"
      );
    } catch (err) {
      get().pushToast("error", String(err));
    } finally {
      set((s) => ({ loading: { ...s.loading, togglingGateway: false } }));
    }
  },

  setGatewayMode: async (mode) => {
    set((s) => ({ loading: { ...s.loading, switchingMode: true } }));
    try {
      const gw = await api.gatewaySetMode(mode);
      set({ gateway: { ...defaultGateway, ...gw } });
      const data = await api.bootstrap();
      get().applyBootstrap(data);
      const tip =
        mode === "smart"
          ? "已切换为：智能分流（国内直连、海外走代理）"
          : mode === "global"
          ? "已切换为：全部走代理"
          : "已暂停代理";
      get().pushToast("info", tip);
    } catch (err) {
      get().pushToast("error", String(err));
    } finally {
      set((s) => ({ loading: { ...s.loading, switchingMode: false } }));
    }
  },

  importSubscription: async (name, url) => {
    set((s) => ({ loading: { ...s.loading, importingSub: true } }));
    try {
      const data = await api.subscriptionImport(name, url);
      get().applyBootstrap(data);
      set({ subModalOpen: false });
      get().pushToast("success", "订阅导入成功");
      return true;
    } catch (err) {
      get().pushToast("error", String(err));
      return false;
    } finally {
      set((s) => ({ loading: { ...s.loading, importingSub: false } }));
    }
  },

  refreshSubscription: async (id) => {
    set((s) => ({ loading: { ...s.loading, refreshingSubId: id } }));
    try {
      const data = await api.subscriptionRefresh(id);
      get().applyBootstrap(data);
      get().pushToast("success", "订阅已更新");
    } catch (err) {
      get().pushToast("error", String(err));
    } finally {
      set((s) => ({ loading: { ...s.loading, refreshingSubId: null } }));
    }
  },

  selectSubscription: async (id) => {
    try {
      const data = await api.subscriptionSelect(id);
      get().applyBootstrap(data);
      get().pushToast("success", "已切换订阅");
    } catch (err) {
      get().pushToast("error", String(err));
    }
  },

  deleteSubscription: async (id) => {
    try {
      const data = await api.subscriptionDelete(id);
      get().applyBootstrap(data);
      get().pushToast("info", "已删除订阅");
    } catch (err) {
      get().pushToast("error", String(err));
    }
  },

  setSubscriptionAutoUpdate: async (id, autoUpdate) => {
    try {
      const list = await api.subscriptionSetAutoUpdate(id, autoUpdate);
      set({ subscriptions: list });
    } catch (err) {
      get().pushToast("error", String(err));
    }
  },

  testAllProxies: async () => {
    set((s) => ({ loading: { ...s.loading, testingAll: true } }));
    try {
      const proxies = await api.proxyTestAll();
      set((s) => ({
        proxies,
        gateway: {
          ...s.gateway,
          activeNodeLatencyMs: proxies.selectedLatencyMs,
        },
      }));
      get().pushToast("success", "测速完成");
    } catch (err) {
      get().pushToast("error", String(err));
    } finally {
      set((s) => ({ loading: { ...s.loading, testingAll: false } }));
    }
  },

  testSingleProxy: async (node) => {
    set((s) => ({ loading: { ...s.loading, testingNodeName: node } }));
    try {
      const proxies = await api.proxyTestOne(node);
      set((s) => ({
        proxies,
        gateway: {
          ...s.gateway,
          activeNodeLatencyMs: proxies.selectedLatencyMs,
        },
      }));
    } catch (err) {
      get().pushToast("error", String(err));
    } finally {
      set((s) => ({ loading: { ...s.loading, testingNodeName: null } }));
    }
  },

  selectProxy: async (group, node) => {
    try {
      const proxies = await api.proxySelect(group, node);
      set((s) => ({
        proxies,
        gateway: {
          ...s.gateway,
          activeNodeName: proxies.selectedNode,
          activeNodeLatencyMs: proxies.selectedLatencyMs,
        },
      }));
      get().pushToast("success", `已切换到：${node === "DIRECT" ? "国内直连" : node}`);
    } catch (err) {
      get().pushToast("error", String(err));
    }
  },

  selectFastestProxy: async () => {
    set((s) => ({ loading: { ...s.loading, autoFastest: true } }));
    try {
      const proxies = await api.proxyAutoFastest();
      const data = await api.bootstrap();
      get().applyBootstrap(data);
      set({ proxies });
      get().pushToast("success", `已切换到最快线路：${proxies.selectedNode}`);
    } catch (err) {
      get().pushToast("error", String(err));
    } finally {
      set((s) => ({ loading: { ...s.loading, autoFastest: false } }));
    }
  },

  runNetworkRescue: async () => {
    set((s) => ({ loading: { ...s.loading, rescuing: true } }));
    try {
      const report = await api.networkRescueAll();
      const data = await api.bootstrap();
      get().applyBootstrap(data);
      set({ rescueReport: report });
      get().pushToast(report.success ? "success" : "warning", report.summary);
    } catch (err) {
      get().pushToast("error", String(err));
    } finally {
      set((s) => ({ loading: { ...s.loading, rescuing: false } }));
    }
  },

  runFullEnvCheck: async () => {
    if (get().loading.inspectingEnv) return;
    set((s) => ({ loading: { ...s.loading, inspectingEnv: true } }));
    try {
      let env: NetworkEnvironmentReport | null = null;
      if (isTauriRuntime()) {
        try {
          env = await api.networkEnvInspect();
          set({ envReport: env });
        } catch (err) {
          get().pushToast("warning", `出口检测未完成：${String(err)}`);
        }
      }
      const proxyActive = Boolean(
        get().gateway.enabled ||
          get().forceTakeover.enabled ||
          env?.detectedSystemProxy ||
          env?.routeModeSummary.includes("虚拟网卡")
      );
      try {
        const webrtc = await runWebRtcLeakTest({
          domesticIp: env?.domesticIp.reachable ? env.domesticIp.ip : undefined,
          effectiveIp: env?.effectiveIp.reachable
            ? env.effectiveIp.ip
            : undefined,
          proxyActive,
        });
        // 先展示泄露结果，归属地查到后再补上，避免一直转圈
        set({ webrtcReport: webrtc });
        if (isTauriRuntime() && webrtc.publicIps.length > 0) {
          const geoDetails = await api
            .ipGeoLookup(webrtc.publicIps)
            .catch(() => []);
          set({ webrtcReport: { ...webrtc, publicIpDetails: geoDetails } });
        }
      } catch {
        // WebRTC 不可用时静默跳过
      }
    } finally {
      set((s) => ({ loading: { ...s.loading, inspectingEnv: false } }));
    }
  },

  refreshOpenPorts: async () => {
    if (!isTauriRuntime()) return;
    set((s) => ({ loading: { ...s.loading, refreshingPorts: true } }));
    try {
      const ports = await api.portsList();
      set((s) => ({ telemetry: { ...s.telemetry, openPorts: ports } }));
    } catch (err) {
      get().pushToast("error", String(err));
    } finally {
      set((s) => ({ loading: { ...s.loading, refreshingPorts: false } }));
    }
  },

  refreshForceTakeover: async () => {
    if (!isTauriRuntime()) return;
    try {
      const ft = await api.forceTakeoverStatus();
      set({ forceTakeover: ft });
    } catch {
      // 忽略静默刷新失败
    }
  },

  toggleForceTakeover: async (params) => {
    const grouped = (params.enabled ? params.targetKind : get().forceTakeover.targetKind) === "app_groups";
    set((s) => ({ loading: { ...s.loading, togglingTakeover: true } }));
    try {
      const data = await api.forceTakeoverToggle(params);
      get().applyBootstrap(data);
      get().pushToast(
        "success",
        params.enabled
          ? (grouped ? "已开启指定软件强制代理（WinGate 自建虚拟网卡）" : "已开启电脑代理")
          : (grouped ? "已关闭 WinGate 软件分流，已恢复原网络设置" : "已关闭电脑代理，已恢复原网络设置")
      );
      return true;
    } catch (err) {
      get().pushToast("error", String(err));
      return false;
    } finally {
      set((s) => ({ loading: { ...s.loading, togglingTakeover: false } }));
    }
  },

  setHomeTun: async (enabled) => {
    set((s) => ({ loading: { ...s.loading, togglingHomeTun: true } }));
    try {
      const data = await api.setHomeTun(enabled);
      get().applyBootstrap(data);
      get().pushToast(
        "success",
        enabled
          ? "已开启独立 TUN 模式（全局使用我的线路订阅接管）"
          : "已关闭独立 TUN 模式"
      );
      return true;
    } catch (err) {
      get().pushToast("error", String(err));
      return false;
    } finally {
      set((s) => ({ loading: { ...s.loading, togglingHomeTun: false } }));
    }
  },

  applyProxyRoutes: async (targetPort) => {
    if (!isTauriRuntime()) return false;
    set((s) => ({ loading: { ...s.loading, togglingTakeover: true } }));
    try {
      const data = await api.applyProxyRoutes(targetPort);
      get().applyBootstrap(data);
      get().pushToast("success", "已启用强制代理分流，选定软件将通过指定代理端口联网");
      return true;
    } catch (err) {
      get().pushToast("error", String(err));
      return false;
    } finally {
      set((s) => ({ loading: { ...s.loading, togglingTakeover: false } }));
    }
  },

  dismissCrashBanner: async () => {
    try {
      await api.crashBannerDismiss();
      set((s) => ({ gateway: { ...s.gateway, uncleanExitDetected: false } }));
    } catch {
      set((s) => ({ gateway: { ...s.gateway, uncleanExitDetected: false } }));
    }
  },

  scanBackgroundProcesses: async (silent = false) => {
    if (!isTauriRuntime()) return;
    if (!silent) {
      set((s) => ({ loading: { ...s.loading, scanningBackground: true } }));
    }
    try {
      const scan = await api.backgroundProcessesScan();
      set({ backgroundScan: scan });
    } catch (err) {
      if (!silent) {
        get().pushToast("error", `扫描后台进程失败：${String(err)}`);
      }
    } finally {
      if (!silent) {
        set((s) => ({ loading: { ...s.loading, scanningBackground: false } }));
      }
    }
  },

  terminateBackgroundGroup: async (groupId, processes, exeNames) => {
    if (!isTauriRuntime()) return null;
    set((s) => ({ loading: { ...s.loading, terminatingGroupId: groupId } }));
    try {
      const res = await api.backgroundProcessesTerminate(processes, exeNames);
      set({
        backgroundScan: res.updatedScan,
        lastTerminateResult: res,
      });
      get().pushToast(res.allExited ? "success" : "warning", res.summary);
      return res;
    } catch (err) {
      get().pushToast("error", `结束进程失败：${String(err)}`);
      return null;
    } finally {
      set((s) => ({ loading: { ...s.loading, terminatingGroupId: null } }));
    }
  },

  clearTerminateResult: () => set({ lastTerminateResult: null }),

  setBackgroundGroupDirect: async (groupId, exeNames, pathRules, enabled) => {
    if (!isTauriRuntime()) return false;
    set((s) => ({ loading: { ...s.loading, togglingGroupDirectId: groupId } }));
    try {
      const data = await api.backgroundGroupSetDirect(
        exeNames,
        pathRules,
        enabled
      );
      get().applyBootstrap(data);
      const refreshed = await api.backgroundProcessesScan();
      set({ backgroundScan: refreshed });
      if (enabled && data.gateway.directMode) {
        get().pushToast(
          "warning",
          "已加入本地直连名单，关闭「一键直连」后立即生效"
        );
      } else if (enabled && !data.gateway.enabled) {
        get().pushToast(
          "warning",
          "已加入本地直连名单，但未检测到可用代理端口，请先开启代理软件"
        );
      } else {
        get().pushToast(
          "success",
          enabled
            ? "已将该组进程加入本地直连名单"
            : "已取消该组进程的本地直连规则"
        );
      }
      return true;
    } catch (err) {
      get().pushToast("error", String(err));
      return false;
    } finally {
      set((s) => ({ loading: { ...s.loading, togglingGroupDirectId: null } }));
    }
  },

  uninstallWindowsWidgets: async () => {
    if (!isTauriRuntime()) return null;
    set((s) => ({ loading: { ...s.loading, uninstallingWidgets: true } }));
    try {
      const res = await api.backgroundWidgetsUninstall();
      set({ backgroundScan: res.updatedScan });
      get().pushToast(res.allClean ? "success" : "warning", res.summary);
      return res;
    } catch (err) {
      get().pushToast("error", `卸载小组件失败：${String(err)}`);
      return null;
    } finally {
      set((s) => ({ loading: { ...s.loading, uninstallingWidgets: false } }));
    }
  },

  updateSettings: async (patch, toastMessage) => {
    const prev = get().settings;
    const next: AppSettings = { ...prev, ...patch };
    applyThemeToDocument(next.theme);
    set({ settings: next });
    if (!isTauriRuntime()) {
      if (toastMessage) get().pushToast("success", toastMessage);
      return true;
    }
    try {
      const saved = await api.settingsUpdate(next);
      set({
        settings: {
          ...defaultSettings,
          ...saved,
          customDirectProcesses: saved.customDirectProcesses ?? [],
          customDirectPathRules: saved.customDirectPathRules ?? [],
        },
      });
      get().pushToast("success", toastMessage || "设置已保存");
      return true;
    } catch (err) {
      set({ settings: prev });
      applyThemeToDocument(prev.theme);
      get().pushToast("error", String(err));
      return false;
    }
  },

  setAppRouteMode: async (exeName, mode, displayLabel) => {
    const { patch, label } = buildAppRouteModePatch(
      get().settings,
      exeName,
      mode,
      displayLabel
    );
    const toast =
      mode === "direct"
        ? `${label} 已设为强制走本地`
        : mode === "proxy"
        ? `${label} 已设为强制走代理`
        : `${label} 已设为不管（按默认规则走）`;
    const ok = await get().updateSettings(patch, toast);
    if (!ok || !isTauriRuntime()) return ok;

    if (mode === "direct" && !get().gateway.enabled && !get().gateway.directMode) {
      try {
        get().applyBootstrap(await api.applyAppRoutes());
      } catch {
        // 规则已保存，尚未选择代理入口时无需覆盖原报错
      }
    }
    return true;
  },
}));
