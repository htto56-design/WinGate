export type GatewayMode = "smart" | "global" | "direct";
export type CoreStatus = "running" | "paused" | "starting" | "error";
export type ThemeMode = "system" | "light" | "dark";
export type NavTab = "home" | "processes" | "devices" | "proxy" | "subscriptions" | "bypass" | "audit" | "recovery" | "settings";

export type AppFamily =
  | "openai"
  | "chrome"
  | "antigravity"
  | "wps"
  | "edge"
  | "wechat"
  | "qq"
  | "workbuddy"
  | "doubao"
  | "doubaowork"
  | "qoder"
  | `${string}.exe`;
export type FamilyRoute = "proxy" | "direct";
export type AppRouteMode = "direct" | "proxy" | "default";
export interface AppSettings {
  familyRoutes: Partial<Record<AppFamily, FamilyRoute>>;
  autoStart: boolean;
  minimizeToTray: boolean;
  theme: ThemeMode;
  mixedPort: number;
  autoUpdateSubscriptions: boolean;
  monitorLocalWhenPaused: boolean;
  directAppWhitelistEnabled: boolean;
  bypassWechat: boolean;
  bypassQq: boolean;
  bypassEdge: boolean;
  bypassWorkbuddy: boolean;
  customDirectProcesses: string[];
  customDirectPathRules: string[];
  pausedDirectProcesses: string[];
}

export interface SubscriptionItem {
  id: string;
  name: string;
  url: string;
  updatedAt: number;
  autoUpdate: boolean;
  uploadBytes: number | null;
  downloadBytes: number | null;
  totalBytes: number | null;
  expireTimestamp: number | null;
  nodeCount: number;
  isActive: boolean;
  lastError: string | null;
}

export interface ProxyNode {
  name: string;
  protocol: string;
  regionCode: string;
  regionName: string;
  flag: string;
  latencyMs: number | null;
  tested: boolean;
  alive: boolean;
}

export interface SceneBinding {
  sceneId: string;
  label: string;
  description: string;
  groupName: string;
  selected: string;
  options: string[];
}

export interface ProxyOverview {
  primaryGroup: string;
  selectedNode: string;
  selectedLatencyMs: number | null;
  scenes: SceneBinding[];
  nodes: ProxyNode[];
}

export interface PersonalRule {
  id: string;
  domain: string;
  action: "direct" | "proxy";
  createdAt: number;
}

export interface SpeedSample {
  timestamp: number;
  proxyBps: number;
  directBps: number;
  downBps: number;
  upBps: number;
}

export interface RecentDomainHit {
  domain: string;
  friendlyName: string;
  routeKind: "direct" | "proxy";
  nodeName: string;
  lastSeen: number;
  slowOrFailed: boolean;
}

export interface NetworkAdapterStat {
  id: string;
  name: string;
  description: string;
  adapterType: "wifi" | "ethernet" | "other";
  linkSpeedMbps: number;
  downBps: number;
  upBps: number;
  totalInBytes: number;
  totalOutBytes: number;
  isPrimary: boolean;
}

export interface ProcessTrafficStat {
  pid: number;
  name: string;
  displayName: string;
  exePath: string;
  downBps: number;
  upBps: number;
  sessionBytes: number;
  tcpConnections: number;
  udpEndpoints: number;
  remoteTargets: string[];
  channels: string[];
  services: string[];
}

export interface DailyTrafficPoint {
  dateKey: string;
  label: string;
  uploadBytes: number;
  downloadBytes: number;
  totalBytes: number;
}

export interface ChannelSummary {
  channelId: "wingate_proxy" | "external_proxy" | "direct_nic" | "lan_local" | string;
  label: string;
  detail: string;
  downBps: number;
  upBps: number;
  totalBps: number;
  connections: number;
  processCount: number;
}

export interface LiveFlowItem {
  id: string;
  pid: number;
  processName: string;
  displayName: string;
  exePath: string;
  localPort: number;
  remoteIp: string;
  remotePort: number;
  remoteTarget: string;
  resolvedDomain: string;
  serviceLabel: string;
  remoteCountry: string;
  remoteFlag: string;
  channelId: string;
  channelLabel: string;
  exitLabel: string;
  matchedRule: string;
  downBps: number;
  upBps: number;
  sessionBytes: number;
}

export interface OpenPortInfo {
  protocol: "TCP" | "UDP" | string;
  port: number;
  bindAddress: string;
  scope: "local_only" | "lan_exposed" | string;
  pid: number;
  processName: string;
  displayName: string;
  exePath: string;
  activePeers: number;
  inUse: boolean;
  serviceHint: string;
  riskLevel: "safe" | "notice" | "high" | string;
  riskReason: string;
}

export interface IpGeoInfo {
  reachable: boolean;
  ip: string;
  country: string;
  countryCode: string;
  flag: string;
  region: string;
  city: string;
  isp: string;
  source: string;
  detail: string;
}

export interface DnsLeakInfo {
  checked: boolean;
  resolverIp: string;
  resolverLocation: string;
  status: "safe" | "warning" | "unknown" | string;
  summary: string;
}

export interface NetworkEnvironmentReport {
  checkedAt: number;
  routeModeSummary: string;
  detectedSystemProxy: string | null;
  detectedProxyProcess: string | null;
  domesticIp: IpGeoInfo;
  effectiveIp: IpGeoInfo;
  cloudflareCountry: string | null;
  cloudflareIp: string | null;
  dnsLeak: DnsLeakInfo;
  totalPortCount: number;
  exposedPortCount: number;
  inUsePortCount: number;
  highRiskPortCount: number;
}

export interface WebRtcLeakResult {
  checked: boolean;
  status: "safe" | "notice" | "leak" | "unsupported";
  title: string;
  detail: string;
  publicIps: string[];
  publicIpDetails: IpGeoInfo[];
  localIps: string[];
  mdnsProtected: boolean;
}

export interface RouteAppSummary {
  name: string;
  displayName: string;
  downBps: number;
  upBps: number;
  connections: number;
  viaLabel: string;
}

export interface TelemetrySnapshot {
  appRoutes: Record<string, { broadband: number; direct: number; proxy: number; bypassedByTun?: number }>;
  appEntryLost: boolean;
  conflictTunName?: string | null;
  conflictTunOwner?: string | null;
  wingateTunActive?: boolean;
  upstreamProxyLabel?: string | null;
  upstreamProxyPort?: number | null;
  systemProxyEnabled?: boolean;
  systemProxyServer?: string;
  downBps: number;
  upBps: number;
  proxyBps: number;
  directBps: number;
  proxyDownBps: number;
  proxyUpBps: number;
  directDownBps: number;
  directUpBps: number;
  proxyApps: RouteAppSummary[];
  directApps: RouteAppSummary[];
  todayTotalBytes: number;
  todayDownBytes: number;
  todayUpBytes: number;
  activeConnections: number;
  activeAdapterName: string;
  monitoringLocal: boolean;
  history: SpeedSample[];
  recentDomains: RecentDomainHit[];
  adapters: NetworkAdapterStat[];
  topProcesses: ProcessTrafficStat[];
  dailyHistory: DailyTrafficPoint[];
  channels: ChannelSummary[];
  liveFlows: LiveFlowItem[];
  openPorts: OpenPortInfo[];
}

export interface GatewaySnapshot {
  recoveryNotice: string | null;
  directMode: boolean;
  status: CoreStatus;
  enabled: boolean;
  mode: GatewayMode;
  activeSubscriptionId: string | null;
  activeNodeName: string;
  activeNodeLatencyMs: number | null;
  mixedPort: number;
  coreVersion: string;
  lastError: string | null;
  uncleanExitDetected: boolean;
  isAdmin: boolean | null;
}

export interface RescueStepResult {
  label: string;
  ok: boolean;
  detail: string;
}

export interface RescueReport {
  success: boolean;
  summary: string;
  steps: RescueStepResult[];
}

export interface HealthCheckItem {
  name: string;
  category: "domestic" | "overseas";
  reachable: boolean;
  latencyMs: number | null;
  detail: string;
}

export interface HealthCheckReport {
  diagnosisLevel: "healthy" | "warning" | "error";
  diagnosisTitle: string;
  diagnosisDetail: string;
  items: HealthCheckItem[];
}

export interface DetectedProxyPort {
  port: number;
  processName: string;
  displayName: string;
  protocolHint: string;
}

export interface ForceTakeoverStatus {
  enabled: boolean;
  targetKind: "app_groups" | "external_port" | "wingate_sub" | string;
  targetPort: number;
  targetProtocol: "auto" | "socks5" | "http" | string;
  targetLabel: string;
  adapterName: string;
  physicalInterface: string;
  detectedPorts: DetectedProxyPort[];
  conflictAdapter: string | null;
  wingateTunActive?: boolean;
  conflictAdapterOwner?: string | null;
}

export interface BootstrapPayload {
  gateway: GatewaySnapshot;
  settings: AppSettings;
  subscriptions: SubscriptionItem[];
  proxies: ProxyOverview;
  rules: PersonalRule[];
  telemetry: TelemetrySnapshot;
  forceTakeover: ForceTakeoverStatus;
}

export type InspectorTarget =
  | { kind: "node"; nodeName: string }
  | { kind: "process"; processName: string }
  | { kind: "flow"; flowId: string }
  | { kind: "port"; key: string }
  | null;

export interface ToastItem {
  id: string;
  tone: "info" | "success" | "warning" | "error";
  message: string;
}

export interface BackgroundProcessItem {
  startToken: string;
  pid: number;
  parentPid: number;
  name: string;
  displayName: string;
  exePath: string;
  memoryBytes: number;
  hasWindow: boolean;
  downBps: number;
  upBps: number;
  activeConnections: number;
  directRouted: boolean;
}

export interface BackgroundProcessGroup {
  groupId: string;
  title: string;
  reason: string;
  importance: "unimportant" | "normal" | "protected" | string;
  canTerminate: boolean;
  hasVisibleWindow: boolean;
  processCount: number;
  totalMemoryBytes: number;
  downBps: number;
  upBps: number;
  activeConnections: number;
  exeNames: string[];
  pathRules: string[];
  pids: number[];
  directEnabled: boolean;
  directPartial: boolean;
  routeBroadband: number;
  routeDirect: number;
  routeProxy: number;
  routeBypassedByTun: number;
  processes: BackgroundProcessItem[];
}

export interface BackgroundScanReport {
  scannedAt: number;
  totalProcessCount: number;
  unimportantGroupCount: number;
  unimportantProcessCount: number;
  unimportantMemoryBytes: number;
  groups: BackgroundProcessGroup[];
}

export interface TerminateGroupResult {
  requestedCount: number;
  terminatedCount: number;
  skippedProtectedCount: number;
  remainingPids: number[];
  remainingNames: string[];
  allExited: boolean;
  summary: string;
  updatedScan: BackgroundScanReport;
}

export interface WidgetsUninstallResult {
  removedPackages: string[];
  terminatedCount: number;
  allClean: boolean;
  summary: string;
  updatedScan: BackgroundScanReport;
}

export interface RuleFileStatus {
  name: string;
  localModified: number | null;
  upstreamUpdated: string | null;
  status: "unchecked" | "missing" | "unknown" | "same" | "different";
}

export interface DiagnosticLogsSnapshot {
  logPath: string;
  crashLogPath: string;
  totalLines: number;
  errorCount: number;
  crashCount: number;
  recentErrors: string[];
  recentLines: string[];
  crashLines: string[];
}
