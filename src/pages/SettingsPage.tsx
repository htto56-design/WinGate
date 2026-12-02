import { useEffect, useState } from "react";
import { Download, LogOut, ShieldCheck } from "lucide-react";
import { api, isTauriRuntime } from "../api/tauri";
import { DiagnosticLogsPanel } from "../components/DiagnosticLogsPanel";
import { ToggleSwitch } from "../components/ToggleSwitch";
import type { RuleFileStatus, ThemeMode } from "../types";
import { useAppStore } from "../stores/useAppStore";

const THEME_OPTIONS: Array<{ value: ThemeMode; label: string }> = [
  { value: "system", label: "跟随系统" },
  { value: "light", label: "浅色" },
  { value: "dark", label: "深色" },
];

const ruleStatusText: Record<RuleFileStatus["status"], string> = {
  unchecked: "尚未比对", missing: "本机缺少文件", unknown: "上游没有可用校验值",
  same: "与上游一致", different: "与上游内容不同",
};
const ruleLabels: Record<string, string> = {
  "country.mmdb": "IP 归属地", "geoip.dat": "IP 分流", "geosite.dat": "域名分流",
};
const utilityButton = "px-3.5 py-2 rounded-control border border-hairline text-[13px] font-medium disabled:opacity-50";

export function SettingsPage() {
  const isAdmin = useAppStore((s) => s.gateway.isAdmin);
  const settings = useAppStore((s) => s.settings);
  const updateSettings = useAppStore((s) => s.updateSettings);
  const quitAllProcesses = useAppStore((s) => s.quitAllProcesses);
  const pushToast = useAppStore((s) => s.pushToast);
  const [exporting, setExporting] = useState(false);
  const [backupBusy, setBackupBusy] = useState(false);
  const [rules, setRules] = useState<RuleFileStatus[]>([]);
  const [ruleError, setRuleError] = useState("");
  const [checkingRules, setCheckingRules] = useState(false);
  const [loadingRules, setLoadingRules] = useState(true);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    let active = true;
    api.ruleFileStatus(false).then(rows => { if (active) setRules(rows); })
      .catch(err => { if (active) setRuleError(String(err)); })
      .finally(() => { if (active) setLoadingRules(false); });
    return () => { active = false; };
  }, []);

  const checkRules = async () => {
    setCheckingRules(true);
    setRuleError("");
    try { setRules(await api.ruleFileStatus(true)); }
    catch (err) { setRuleError(String(err)); }
    finally { setCheckingRules(false); }
  };
  const handleBackup = async (restore: boolean) => {
    setBackupBusy(true);
    try {
      if (restore) {
        const saved = await api.restoreAppRoutes();
        if (saved) {
          useAppStore.setState({ settings: saved });
          pushToast("success", "软件分流名单已恢复");
        }
      } else {
        const path = await api.exportAppRoutes();
        if (path) pushToast("success", "软件分流备份已保存到 " + path);
      }
    } catch (err) { pushToast("error", String(err)); }
    finally { setBackupBusy(false); }
  };
  const exportLog = async () => {
    setExporting(true);
    try {
      const path = await api.exportDiagnosticLog();
      if (path) pushToast("success", "日志已保存到 " + path);
    } catch (error) {
      pushToast("error", "导出失败：" + String(error));
    } finally {
      setExporting(false);
    }
  };
  return (
      <section className="space-y-2.5">
        <div className="hig-card p-4 flex items-start gap-3">
          <ShieldCheck size={20} className="text-accent shrink-0" />
          <div><h2 className="font-semibold">运行权限 · {isAdmin === null ? "尚未确认" : isAdmin ? "已获得管理员权限" : "普通权限"}</h2>
            <p className="text-[12px] text-ink-secondary mt-1">WinGate 每次启动都会申请管理员权限，用于调整系统代理和虚拟网卡。Windows 提示时，请核对程序名称后确认。</p>
          </div>
        </div>
        <h2 className="text-[14px] font-semibold text-ink">运行偏好</h2>
        <div className="hig-card divide-y divide-hairline">
          <div className="px-5 py-4 flex items-center justify-between gap-4">
            <div>
              <div className="text-[14px] font-medium text-ink">
                开机自动启动（静默放进右下角托盘）
              </div>
              <div className="text-[12px] text-ink-secondary mt-0.5">
                登录 Windows 后在任务栏时钟旁运行，需要时再打开窗口。
              </div>
            </div>
            <ToggleSwitch
              checked={settings.autoStart}
              onChange={(v) =>
                void updateSettings(
                  { autoStart: v },
                  v ? "已开启开机自动启动" : "已关闭开机自动启动"
                )
              }
              ariaLabel="开机自动启动"
            />
          </div>

          <div className="px-5 py-4 flex items-center justify-between gap-4">
            <div>
              <div className="text-[14px] font-medium text-ink">
                点右上角关闭时收进右下角托盘
              </div>
              <div className="text-[12px] text-ink-secondary mt-0.5">
                关闭窗口后继续在后台运行。要停止程序，可以点击下方的「彻底退出」。
              </div>
            </div>
            <ToggleSwitch
              checked={settings.minimizeToTray}
              onChange={(v) =>
                void updateSettings(
                  { minimizeToTray: v },
                  v ? "关闭窗口时将收进右下角托盘" : "关闭窗口时将直接退出程序"
                )
              }
              ariaLabel="关闭窗口时收进托盘"
            />
          </div>

          <div className="px-5 py-4 flex items-center justify-between gap-4">
            <div>
              <div className="text-[14px] font-medium text-ink">
                后台持续统计本机流量并保留历史记录
              </div>
              <div className="text-[12px] text-ink-secondary mt-0.5">
                不开代理也能记录每天的流量消耗，数据保存在本地数据库，重启或退出不丢失
              </div>
            </div>
            <ToggleSwitch
              checked={settings.monitorLocalWhenPaused}
              onChange={(v) =>
                void updateSettings(
                  { monitorLocalWhenPaused: v },
                  v ? "已开启本机流量历史统计" : "已暂停本机流量统计"
                )
              }
              ariaLabel="后台持续统计本机流量"
            />
          </div>

          <div className="px-5 py-4 flex items-center justify-between gap-4">
            <div>
              <div className="text-[14px] font-medium text-ink">界面外观</div>
              <div className="text-[12px] text-ink-secondary mt-0.5">
                自动跟随 Windows 浅色或深色主题
              </div>
            </div>
            <div className="flex items-center p-0.5 rounded-control bg-[var(--bg-control)] border border-hairline/60">
              {THEME_OPTIONS.map((opt) => (
                <button
                  key={opt.value}
                  type="button"
                  onClick={() => void updateSettings({ theme: opt.value })}
                  className={`px-3 py-1 rounded-[6px] text-[12px] font-medium transition-all ${
                    settings.theme === opt.value
                      ? "bg-surface text-ink shadow-[0_1px_2px_rgba(0,0,0,0.08)]"
                      : "text-ink-secondary hover:text-ink"
                  }`}
                >
                  {opt.label}
                </button>
              ))}
            </div>
          </div>

          <div className="px-5 py-4 flex items-center justify-between gap-4 flex-wrap">
            <div>
              <h3 className="text-[14px] font-medium">软件分流备份</h3>
              <p className="text-xs text-ink-secondary mt-1">保存软件组线路、常用软件开关、后台软件名单、已暂停的软件和目录规则。恢复时会替换当前分流名单。</p>
            </div>
            <div className="flex gap-2">
              <button type="button" className={utilityButton} disabled={backupBusy || !isTauriRuntime()} onClick={() => void handleBackup(false)}>备份到文件</button>
              <button type="button" className={utilityButton} disabled={backupBusy || !isTauriRuntime()} onClick={() => void handleBackup(true)}>从文件恢复</button>
            </div>
          </div>
          <div className="px-5 py-4 space-y-3">
            <div className="flex items-center justify-between gap-4 flex-wrap">
              <div>
                <h3 className="text-[14px] font-medium">IP 与域名规则库</h3>
                <p className="text-xs text-ink-secondary mt-1">点击检查时才连接 GitHub，读取 MetaCubeX 的发布信息并核对本地文件，规则文件不会被替换。</p>
              </div>
              <button type="button" className={utilityButton} disabled={checkingRules || loadingRules || !isTauriRuntime()} onClick={() => void checkRules()}>{checkingRules ? "正在比对…" : "检查更新"}</button>
            </div>
            {rules.map(row => <div key={row.name} className="flex flex-wrap justify-between gap-x-3 gap-y-1 text-xs text-ink-secondary">
              <span>{ruleLabels[row.name]} · {row.name}</span>
              <span>{row.localModified != null && "本地修改 " + new Date(row.localModified * 1000).toLocaleDateString() + " · "}{row.upstreamUpdated && "上游更新 " + new Date(row.upstreamUpdated).toLocaleDateString() + " · "}{ruleStatusText[row.status]}</span>
            </div>)}
            {ruleError && <p role="status" className="text-xs text-[var(--status-red)]">{ruleError}</p>}
          </div>
          <div className="px-5 py-4 space-y-3">
            <div className="flex items-center justify-between gap-4 flex-wrap">
              <div>
                <h3 className="text-[14px] font-medium text-ink">诊断与报错日志</h3>
                <p className="text-[12px] text-ink-secondary mt-0.5">查看及保存近期运行记录、报错与崩溃日志（`startup-error.log`），便于排查断网、分流和闪退问题。</p>
              </div>
              <button type="button" onClick={() => void exportLog()} disabled={exporting || !isTauriRuntime()}
                className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-control border border-hairline text-[13px] font-medium disabled:opacity-50">
                <Download size={15} />{exporting ? "正在导出…" : "导出诊断日志"}
              </button>
            </div>
            <DiagnosticLogsPanel compact />
          </div>
          <div className="px-5 py-4 flex items-center justify-between gap-4 flex-wrap">
            <div>
              <div className="text-[14px] font-medium text-ink">
                彻底退出并结束全部进程
              </div>
              <div className="text-[12px] text-ink-secondary mt-0.5">
                立刻保存当前流量历史记录，同时结束主程序及全部后台核心进程（等同于右键托盘退出）
              </div>
            </div>
            <button
              type="button"
              onClick={() => void quitAllProcesses()}
              className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-control border border-[var(--status-red)]/40 bg-[var(--status-red-soft)] hover:bg-[var(--status-red)] hover:text-white text-[var(--status-red)] text-[13px] font-medium transition-colors cursor-pointer"
            >
              <LogOut className="w-4 h-4" strokeWidth={1.75} />
              彻底退出
            </button>
          </div>
        </div>
      </section>
  );
}
