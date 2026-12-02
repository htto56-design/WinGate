import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { readText, writeText } from "@tauri-apps/plugin-clipboard-manager";

import type {
  AppSettings,
  BackgroundScanReport,
  BackgroundProcessItem,
  BootstrapPayload,
  DiagnosticLogsSnapshot,
  ForceTakeoverStatus,
  GatewayMode,
  GatewaySnapshot,
  HealthCheckReport,
  IpGeoInfo,
  NetworkEnvironmentReport,
  OpenPortInfo,
  PersonalRule,
  ProxyOverview,
  RescueReport,
  RuleFileStatus,
  SubscriptionItem,
  TelemetrySnapshot,
  TerminateGroupResult,
  WidgetsUninstallResult,
} from "../types";

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export const api = {
  bootstrap: () => invoke<BootstrapPayload>("app_bootstrap"),
  diagnosticLogsRead: () => invoke<DiagnosticLogsSnapshot>("diagnostic_logs_read"),
  exportDiagnosticLog: () => invoke<string | null>("export_diagnostic_log"),

  exportAppRoutes: () => invoke<string | null>("export_app_routes"),
  restoreAppRoutes: () => invoke<AppSettings | null>("restore_app_routes"),
  ruleFileStatus: (checkOnline: boolean) => invoke<RuleFileStatus[]>("rule_file_status", { checkOnline }),

  quitAll: () => invoke<void>("app_quit_all"),

  directToggle: (enabled: boolean, restorePrevious: boolean) =>
    invoke<BootstrapPayload>("direct_toggle", { enabled, restorePrevious }),

  setHomeTun: (enabled: boolean) =>
    invoke<BootstrapPayload>("set_home_tun", { enabled }),

  gatewayToggle: (enabled: boolean) =>
    invoke<GatewaySnapshot>("gateway_toggle", { enabled }),

  gatewaySetMode: (mode: GatewayMode) =>
    invoke<GatewaySnapshot>("gateway_set_mode", { mode }),

  subscriptionImport: (name: string, url: string) =>
    invoke<BootstrapPayload>("subscription_import", { name, url }),

  subscriptionRefresh: (id: string) =>
    invoke<BootstrapPayload>("subscription_refresh", { id }),

  subscriptionSelect: (id: string) =>
    invoke<BootstrapPayload>("subscription_select", { id }),

  subscriptionDelete: (id: string) =>
    invoke<BootstrapPayload>("subscription_delete", { id }),

  subscriptionSetAutoUpdate: (id: string, autoUpdate: boolean) =>
    invoke<SubscriptionItem[]>("subscription_set_auto_update", {
      id,
      autoUpdate,
    }),

  proxyTestAll: () => invoke<ProxyOverview>("proxy_test_all"),

  proxyTestOne: (node: string) =>
    invoke<ProxyOverview>("proxy_test_one", { node }),

  proxySelect: (group: string, node: string) =>
    invoke<ProxyOverview>("proxy_select", { group, node }),

  proxyAutoFastest: () => invoke<ProxyOverview>("proxy_auto_fastest"),

  ruleQuickFix: (domain: string, action: "direct" | "proxy" | "remove") =>
    invoke<PersonalRule[]>("rule_quick_fix", { domain, action }),

  networkRescueAll: () => invoke<RescueReport>("network_rescue_all"),

  networkHealthCheck: () => invoke<HealthCheckReport>("network_health_check"),

  networkEnvInspect: (ipOnly = false) => invoke<NetworkEnvironmentReport>("network_env_inspect", { ipOnly }),

  ipGeoLookup: (ips: string[]) => invoke<IpGeoInfo[]>("ip_geo_lookup", { ips }),

  openEdgeIpCheck: () => invoke<void>("open_edge_ip_check"),
  pickRouteExecutable: () => invoke<string | null>("pick_route_executable"),
  applyProxyRoutes: (targetPort?: number) =>
    invoke<BootstrapPayload>("apply_proxy_routes", { targetPort: targetPort ?? null }),
  applyAppRoutes: () => invoke<BootstrapPayload>("apply_app_routes"),

  forceTakeoverStatus: () => invoke<ForceTakeoverStatus>("force_takeover_status"),

  forceTakeoverToggle: (params: {
    enabled: boolean;
    targetKind?: string;
    targetPort?: number;
    targetProtocol?: string;
  }) => invoke<BootstrapPayload>("force_takeover_toggle", params),

  portsList: () => invoke<OpenPortInfo[]>("ports_list"),

  crashBannerDismiss: () => invoke<void>("crash_banner_dismiss"),

  settingsUpdate: (settings: AppSettings) =>
    invoke<AppSettings>("settings_update", { settings }),

  telemetrySnapshot: () => invoke<TelemetrySnapshot>("telemetry_snapshot"),

  backgroundProcessesScan: () =>
    invoke<BackgroundScanReport>("background_processes_scan"),

  backgroundProcessesTerminate: (processes: BackgroundProcessItem[], exeNames: string[]) =>
    invoke<TerminateGroupResult>("background_processes_terminate", {
      identities: processes.map(p => [p.pid, p.startToken]),
      exeNames,
    }),

  backgroundGroupSetDirect: (
    exeNames: string[],
    pathRules: string[],
    enabled: boolean
  ) =>
    invoke<BootstrapPayload>("background_group_set_direct", {
      exeNames,
      pathRules,
      enabled,
    }),

  backgroundWidgetsUninstall: () =>
    invoke<WidgetsUninstallResult>("background_widgets_uninstall"),

  onTelemetry: (cb: (snap: TelemetrySnapshot) => void): Promise<UnlistenFn> =>
    listen<TelemetrySnapshot>("wingate://telemetry", (e) => cb(e.payload)),

  onStateChanged: (cb: (snap: GatewaySnapshot) => void): Promise<UnlistenFn> =>
    listen<GatewaySnapshot>("wingate://state-changed", (e) => cb(e.payload)),

  onExitError: (cb: (message: string) => void) =>
    listen<string>("wingate://exit-error", e => cb(e.payload)),

  onRescueDone: (cb: (report: RescueReport) => void): Promise<UnlistenFn> =>
    listen<RescueReport>("wingate://rescue-done", (e) => cb(e.payload)),
};

export async function readClipboardSafe(): Promise<string> {
  try {
    if (isTauriRuntime()) {
      return (await readText()) ?? "";
    }
    return await navigator.clipboard.readText();
  } catch {
    return "";
  }
}

export async function writeClipboardSafe(text: string): Promise<boolean> {
  try {
    if (isTauriRuntime()) {
      await writeText(text);
      return true;
    }
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    return false;
  }
}

export const windowControls = {
  minimize: async () => {
    if (isTauriRuntime()) await getCurrentWindow().minimize();
  },
  toggleMaximize: async () => {
    if (isTauriRuntime()) await getCurrentWindow().toggleMaximize();
  },
  close: async () => {
    if (isTauriRuntime()) await getCurrentWindow().close();
  },
  startDragging: async () => {
    if (isTauriRuntime()) await getCurrentWindow().startDragging();
  },
};
