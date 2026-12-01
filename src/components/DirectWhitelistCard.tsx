import { useMemo, useState } from "react";
import { FolderOpen, Plus, Split, X } from "lucide-react";

import { open as pickFile } from "@tauri-apps/plugin-dialog";
import { api, isTauriRuntime } from "../api/tauri";
import { useAppStore } from "../stores/useAppStore";
import { StatusPill } from "./StatusPill";
import { ToggleSwitch } from "./ToggleSwitch";

const EXCLUDED_SUGGESTION_PROCS = new Set([
  "msedge.exe",
  "system",
  "svchost.exe",
  "wechat.exe",
  "weixin.exe",
  "wechatappex.exe",
  "wechatplayer.exe",
  "wechatutility.exe",
  "wechatbrowser.exe",
  "qq.exe",
  "qqnt.exe",
  "qqsclauncher.exe",
  "qqprotect.exe",
  "tim.exe",
  "mihomo.exe",
  "wingate.exe",
  "xray.exe",
  "v2ray.exe",
  "v2rayn.exe",
  "sing-box.exe",
  "clash.exe",
  "clash-verge.exe",
]);

/** 仅在展开「添加其他软件」时才订阅正在运行的进程列表，避免白名单卡片每秒随网速重渲染 */
function RunningAppSuggestions({
  customList,
  onPick,
}: {
  customList: string[];
  onPick: (name: string) => void;
}) {
  const topProcesses = useAppStore((s) => s.telemetry.topProcesses);

  const suggestions = useMemo(() => {
    const existing = new Set(customList.map((p) => p.toLowerCase()));
    return topProcesses
      .filter((p) => {
        const lower = p.name.toLowerCase();
        return (
          lower.endsWith(".exe") &&
          !EXCLUDED_SUGGESTION_PROCS.has(lower) &&
          !existing.has(lower)
        );
      })
      .slice(0, 4);
  }, [topProcesses, customList]);

  if (suggestions.length === 0) return null;

  return (
    <div className="flex items-center gap-1.5 flex-wrap">
      <span className="text-[11px] text-ink-secondary">正在运行：</span>
      {suggestions.map((proc) => (
        <button
          key={proc.name}
          type="button"
          onClick={() => onPick(proc.name)}
          className="px-2 py-0.5 rounded-pill text-[11px] bg-sidebar border border-hairline hover:border-[var(--accent)] text-ink transition-colors"
        >
          + {proc.displayName}
        </button>
      ))}
    </div>
  );
}


const presets = [
  { name: "Microsoft Edge", key: "bypassEdge", file: "msedge.exe" },
  { name: "微信", key: "bypassWechat", file: "WeChat.exe" },
  { name: "QQ", key: "bypassQq", file: "QQ.exe" },
] as const;

function programName(raw: string) {
  const base = raw.trim().replace(/^["'](.*)["']$/, "$1").split(/[\\/]/).pop()?.trim() ?? "";
  if (!base || /[<>:"|?*,\x00-\x1f]/.test(base) || /[. ]$/.test(base)) return "";
  if (/^(?:microsoft\s*edge|edge|edge浏览器|微软浏览器)$/i.test(base)) return "msedge.exe";
  if (base === "微信") return "WeChat.exe";
  if (/\.(lnk|msi|bat|cmd|dll)$/i.test(base)) return "";
  const exe = /\.exe$/i.test(base) ? base : base + ".exe";
  return exe.length <= 255 ? exe : "";
}

function LiveAppRoutes({ programs }: { programs: { name: string; files: string[] }[] }) {
  const routes = useAppStore(s => s.telemetry.appRoutes);
  return <div className="space-y-1.5">
    <h3 className="text-xs font-medium">实时连接</h3>
    {programs.map(({name, files}) => {
      const counts = files.map(file => routes?.[file.toLowerCase()]).filter(Boolean);
      const broadband = counts.reduce((sum, c) => sum + c.broadband, 0);
      const direct = counts.reduce((sum, c) => sum + c.direct, 0);
      const proxy = counts.reduce((sum, c) => sum + c.proxy, 0);
      const detail = [broadband && ('本地宽带 ' + broadband + ' 条'), direct && ('直连规则 ' + direct + ' 条'), proxy && ('仍走代理 ' + proxy + ' 条')].filter(Boolean).join(' · ');
      return <div key={name} className="flex flex-wrap items-center justify-between gap-2 text-xs">
        <span>{name}</span><StatusPill tone={proxy ? "amber" : broadband || direct ? "green" : "neutral"}>{detail || "等待可识别的新连接"}</StatusPill>
      </div>;
    })}
    <p className="text-xs text-ink-secondary">每两秒读取一次活动连接。请在软件里打开新网页或发起下载，查看实际线路。</p>
  </div>;
}

export function DirectWhitelistCard() {
  const settings = useAppStore((s) => s.settings);
  const running = useAppStore((s) => s.gateway.enabled);
  const busy = useAppStore(s => s.loading.bootstrapping || s.loading.togglingTakeover || s.loading.togglingDirect || s.loading.togglingGateway);
  const directMode = useAppStore(s => s.gateway.directMode);
  const entryLost = useAppStore(s => s.telemetry.appEntryLost);
  const applyBootstrap = useAppStore(s => s.applyBootstrap);
  const [routeMessage, setRouteMessage] = useState("");
  const save = useAppStore((s) => s.updateSettings);
  const [editing, setEditing] = useState(false);
  const [input, setInput] = useState("");
  const [message, setMessage] = useState("");
  const [saving, setSaving] = useState(false);
  const enabled = settings.directAppWhitelistEnabled;
  const list = settings.customDirectProcesses;
  const paused = settings.pausedDirectProcesses ?? [];
  const software = [...new Set([...list, ...paused])].sort();
  const hasSelection = settings.bypassEdge || settings.bypassWechat || settings.bypassQq || list.length > 0;
  const applyRoutes = async () => {
    if (!isTauriRuntime()) return;
    if (directMode) { setRouteMessage("名单已保存。请先关闭「一键直连」，再启用分流。"); return; }
    try {
      applyBootstrap(await api.applyAppRoutes());
      setRouteMessage("已应用名单，打开新网页后可在下方查看实际连接。");
    } catch (err) {
      setRouteMessage("名单已保存，分流未能接入。" + String(err));
    }
  };
  const activate = async () => {
    setSaving(true);
    try { await applyRoutes(); } finally { setSaving(false); }
  };
  const persist = async (patch: Partial<typeof settings>, notice: string, activateRoute = false) => {
    setSaving(true);
    setRouteMessage("");
    try {
      if (!await save(patch, notice)) return false;
      if (activateRoute) await applyRoutes();
      return true;
    } finally { setSaving(false); }
  };
  const add = async (raw: string) => {
    const name = programName(raw);
    if (!name) { setMessage("请输入程序文件名，或点击「选择 EXE」找到实际使用的程序。"); return; }
    const preset = presets.find((p) => p.file.toLowerCase() === name.toLowerCase());
    const exists = list.some((p) => p.toLowerCase() === name.toLowerCase());
    if (enabled && (preset ? settings[preset.key] : exists)) {
      setMessage(name + " 已在直连名单中。");
      if (!running || entryLost) await activate();
      return;
    }
    const patch = preset ? { [preset.key]: true } : { customDirectProcesses: exists ? list : [...list, name], pausedDirectProcesses: paused.filter(p => p.toLowerCase() !== name.toLowerCase()) };
    if (await persist({ ...patch, directAppWhitelistEnabled: true }, "已保存直连规则：" + name, true)) {
      setInput(""); setMessage(""); setEditing(false);
    } else { setMessage("保存失败，输入已保留。请查看错误提示后重试。"); }
  };
  const choose = async () => {
    try {
      const path = await pickFile({ multiple: false, directory: false, filters: [{ name: "Windows 程序", extensions: ["exe"] }] });
      if (typeof path === "string") { setInput(path); await add(path); }
    } catch (e) { setMessage(String(e)); }
  };
  return (
    <section className="hig-card p-4">
      <fieldset disabled={busy || saving} className="space-y-3 min-w-0">
        <div className="flex items-center justify-between gap-3">
          <div><h2 className="font-semibold flex items-center gap-2"><Split size={17} />指定软件走本地网络</h2>
            <p className="text-xs text-ink-secondary mt-1">打开某个软件的开关，它的新连接走本地宽带；关闭后恢复原线路。关闭整个名单或最后一个软件会停止名单专用的后台代理。</p></div>
          <ToggleSwitch checked={enabled} onChange={(next) => void persist({directAppWhitelistEnabled: next}, next ? "已启用直连名单" : "已关闭软件直连", next && hasSelection)} ariaLabel="启用直连软件规则" />
        </div>
        <div className="divide-y divide-hairline">
          {presets.map(({ name, key }) => {
            const checked = enabled && settings[key];
            return <div key={key} className="flex items-center gap-2 py-1.5 text-xs">
              <span className="flex-1 font-medium">{name}</span>
              <span className="text-ink-secondary">{checked ? "本地直连" : "原线路"}</span>
              <ToggleSwitch checked={checked} ariaLabel={name + " 本地直连"} onChange={next => void persist(
                { directAppWhitelistEnabled: true, [key]: next }, name + (next ? " 已开启本地直连" : " 已恢复原线路"), next
              )}/>
            </div>;
          })}
        </div>
        {software.map(name => {
          const active = list.includes(name);
          const selected = enabled && active;
          return <div key={name} className="flex items-center gap-2 text-xs">
            <span className="flex-1 break-all">{name}</span>
            <span className="text-ink-secondary">{selected ? "本地直连" : "原线路"}</span>
            <ToggleSwitch checked={selected} ariaLabel={name + " 本地直连"} onChange={next => void persist({
              directAppWhitelistEnabled: true,
              customDirectProcesses: next ? [...new Set([...list, name])] : list.filter(p => p !== name),
              pausedDirectProcesses: next ? paused.filter(p => p !== name) : [...new Set([...paused, name])],
            }, name + (next ? " 已开启本地直连" : " 已恢复原线路"), next)} />
            <button type="button" aria-label={"移除 " + name} onClick={() => void persist({
              customDirectProcesses: list.filter(p => p !== name), pausedDirectProcesses: paused.filter(p => p !== name),
            }, "已移除 " + name)}><X size={13}/></button>
          </div>;
        })}
        <div className="flex flex-wrap gap-2">
          <button type="button" className="text-accent inline-flex items-center gap-1 text-xs py-1" onClick={() => {setEditing(!editing);setMessage("");}}><Plus size={13}/>{editing ? "收起" : "添加其他软件"}</button>
        </div>
        {editing && <div className="space-y-2"><form className="flex flex-wrap items-center gap-2" onSubmit={e => {e.preventDefault();void add(input);}}>
          <input autoFocus aria-label="程序名称或 EXE 路径" value={input} onChange={e => {setInput(e.target.value);setMessage("");}} placeholder="程序名称或完整 EXE 路径" className="min-w-0 flex-1 border border-hairline rounded-control bg-canvas px-2 py-1.5 text-xs"/>
          {isTauriRuntime() && <button type="button" onClick={() => void choose()} className="inline-flex items-center gap-1 text-xs text-accent"><FolderOpen size={14}/>选择 EXE</button>}
          <button type="submit" className="bg-accent text-white px-3 py-1.5 rounded-control text-xs">添加</button>
        </form><RunningAppSuggestions customList={software} onPick={n => void add(n)} />
          {message && <p role="status" className="text-xs text-ink-secondary">{message}</p>}</div>}
        {enabled && hasSelection && <>
          {(!running || entryLost) && <div className="rounded-control bg-sidebar p-2.5 space-y-2">
            <p className="text-xs">{entryLost ? "Windows 代理入口已改变，部分连接可能绕过名单。" : "直连名单已保存，WinGate 尚未接入当前代理。"}</p>
            <button type="button" disabled={directMode} onClick={() => void activate()} className="rounded-control bg-accent px-3 py-1.5 text-xs text-white disabled:opacity-50">
              {directMode ? "先关闭一键直连" : entryLost ? "重新接入当前代理" : "立即应用直连名单"}
            </button>
          </div>}
          <LiveAppRoutes programs={[
            ...(settings.bypassEdge ? [{ name: "Microsoft Edge", files: ["msedge.exe"] }] : []),
            ...(settings.bypassWechat ? [{ name: "微信", files: ["wechat.exe","weixin.exe","wechatappex.exe","wechatplayer.exe","wechatutility.exe","wechatbrowser.exe","wechatocr.exe"] }] : []),
            ...(settings.bypassQq ? [{ name: "QQ", files: ["qq.exe","qqnt.exe","qqsclauncher.exe","qqprotect.exe","tim.exe","qqurlmgr.exe"] }] : []),
            ...list.map(name => ({name, files:[name]})),
          ]}/>
        </>}
        {isTauriRuntime() && <div className="text-xs space-y-1">
            <button type="button" className="text-accent underline" onClick={() => void api.openEdgeIpCheck().catch(e => setRouteMessage(String(e)))}>用我正在使用的 Edge 查 IP</button>
            <p className="text-ink-secondary">在 IPPure 查看「My IP」和位置。WinGate 留在托盘时持续分流，彻底退出会恢复原代理。</p>
          </div>}
        {(!enabled || !hasSelection) && <p className="text-xs text-ink-secondary">
          {enabled ? "当前没有软件开启本地直连。" : "软件直连已关闭，已保留你的名单。"}
          {running ? "电脑代理仍在单独运行。" : "软件使用原来的网络线路。"}
        </p>}
        {routeMessage && <p role="status" className="text-xs text-ink-secondary">{routeMessage}</p>}
      </fieldset>
    </section>
  );
}
