import { useMemo, useState } from "react";
import { Check, FolderOpen, Plus, Split, X } from "lucide-react";

import { open as pickFile } from "@tauri-apps/plugin-dialog";
import { isTauriRuntime } from "../api/tauri";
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

export function DirectWhitelistCard() {
  const settings = useAppStore((s) => s.settings);
  const running = useAppStore((s) => s.gateway.enabled);
  const busy = useAppStore((s) => s.loading.bootstrapping);
  const save = useAppStore((s) => s.updateSettings);
  const [editing, setEditing] = useState(false);
  const [input, setInput] = useState("");
  const [message, setMessage] = useState("");
  const [saving, setSaving] = useState(false);
  const enabled = settings.directAppWhitelistEnabled;
  const list = settings.customDirectProcesses;
  const persist = async (patch: Partial<typeof settings>, notice: string) => {
    setSaving(true);
    try { return await save(patch, notice); } finally { setSaving(false); }
  };
  const add = async (raw: string) => {
    const name = programName(raw);
    if (!name) { setMessage("请输入程序文件名，或点击「选择 EXE」找到实际使用的程序。"); return; }
    const preset = presets.find((p) => p.file.toLowerCase() === name.toLowerCase());
    const exists = list.some((p) => p.toLowerCase() === name.toLowerCase());
    if (enabled && (preset ? settings[preset.key] : exists)) {
      setMessage(name + " 已在直连名单中。"); return;
    }
    const patch = preset ? { [preset.key]: true } : { customDirectProcesses: exists ? list : [...list, name] };
    if (await persist({ ...patch, directAppWhitelistEnabled: true }, "已保存直连规则：" + name)) {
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
            <p className="text-xs text-ink-secondary mt-1">选中的软件使用本地宽带，其他软件沿用代理线路。</p></div>
          <ToggleSwitch checked={enabled} onChange={(next) => void persist({directAppWhitelistEnabled: next}, next ? "已启用直连名单" : "已暂停直连名单")} ariaLabel="启用直连软件规则" />
        </div>
        <div className="grid grid-cols-3 gap-2">
          {presets.map(({ name, key }) => {
            const checked = enabled && settings[key];
            return <button type="button" key={key} aria-pressed={checked} onClick={() => void persist({ directAppWhitelistEnabled: true, [key]: !checked }, name + (checked ? " 已移出直连名单" : " 已加入直连名单"))}
              className={"rounded-control border px-2 py-2 text-xs flex items-center justify-center gap-1 " + (checked ? "border-accent bg-[var(--accent-soft)] text-ink" : "border-hairline text-ink-secondary")}>
              {checked && <Check size={13} />}{name}</button>;
          })}
        </div>
        <div className="flex flex-wrap gap-2">{list.map(p => <button key={p} type="button" aria-label={"移除 " + p}
          onClick={() => void persist({ customDirectProcesses: list.filter(v => v !== p) }, "已移除 " + p)}
          className="inline-flex items-center gap-1 text-xs border border-hairline px-2 py-1 rounded-control">{p}<X size={12}/></button>)}
          <button type="button" className="text-accent inline-flex items-center gap-1 text-xs py-1" onClick={() => {setEditing(!editing);setMessage("");}}><Plus size={13}/>{editing ? "收起" : "添加其他软件"}</button>
        </div>
        {editing && <div className="space-y-2"><form className="flex flex-wrap items-center gap-2" onSubmit={e => {e.preventDefault();void add(input);}}>
          <input autoFocus aria-label="程序名称或 EXE 路径" value={input} onChange={e => {setInput(e.target.value);setMessage("");}} placeholder="程序名称或完整 EXE 路径" className="min-w-0 flex-1 border border-hairline rounded-control bg-canvas px-2 py-1.5 text-xs"/>
          {isTauriRuntime() && <button type="button" onClick={() => void choose()} className="inline-flex items-center gap-1 text-xs text-accent"><FolderOpen size={14}/>选择 EXE</button>}
          <button type="submit" className="bg-accent text-white px-3 py-1.5 rounded-control text-xs">添加</button>
        </form><RunningAppSuggestions customList={list} onPick={n => void add(n)} />
          {message && <p role="status" className="text-xs text-ink-secondary">{message}</p>}</div>}
        <div><StatusPill tone={enabled && running ? "green" : "neutral"}>{saving ? "正在保存…" : !enabled ? "名单已暂停" : running ? "WinGate 分流中" : "名单已保存 · 开启电脑代理后生效"}</StatusPill></div>
      </fieldset>
    </section>
  );
}
