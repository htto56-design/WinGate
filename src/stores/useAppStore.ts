import { create } from "zustand";

import { api, isTauriRuntime } from "../api/tauri";
import { runWebRtcLeakTest } from "../utils/webrtcCheck";
import type {
  AppSettings,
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
  ThemeMode,
  ToastItem,
  WebRtcLeakResult,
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
  customDirectProcesses: [],
  pausedDirectProcesses: [],
};

const defaultGateway: GatewaySnapshot = {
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
  targetKind: "external_port",
  targetPort: 10808,
  targetProtocol: "auto",
  targetLabel: "未开启",
  adapterName: "WinGateTakeover",
  physicalInterface: "",
  detectedPorts: [],
  conflictAdapter: null,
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
  dismissCrashBanner: () => Promise<void>;
  updateSettings: (
    patch: Partial<AppSettings>,
    toastMessage?: string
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
  },
  toasts: [],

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
    set((s) => ({ loading: { ...s.loading, togglingTakeover: true } }));
    try {
      const data = await api.forceTakeoverToggle(params);
      get().applyBootstrap(data);
      get().pushToast(
        "success",
        params.enabled
          ? "已开启全局网络接管"
          : "已关闭全局网络接管，网络已恢复"
      );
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
}));
