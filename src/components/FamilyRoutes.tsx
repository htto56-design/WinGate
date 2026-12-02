import { useState } from "react";
import type { AppFamily, FamilyRoute } from "../types";
import { useAppStore } from "../stores/useAppStore";

const families: { id: AppFamily; name: string; members: string }[] = [
  { id: "openai", name: "ChatGPT 与 Codex", members: "桌面应用、Codex 命令行及安装目录内的助手" },
  { id: "wps", name: "WPS Office", members: "文字、表格、演示、PDF、云同步和更新组件" },
  { id: "edge", name: "Microsoft Edge", members: "浏览器及 Edge 安装目录内的组件" },
  { id: "wechat", name: "微信", members: "主程序、小程序、内置浏览器和媒体组件" },
  { id: "qq", name: "QQ 与 TIM", members: "主程序、启动器和安全组件" },
  { id: "workbuddy", name: "WorkBuddy", members: "主程序、沙盒和专属目录内的助手" },
];
const choices = [["follow", "跟随"], ["proxy", "代理"], ["direct", "直连"]] as const;

export function FamilyRoutes({ active, disabled }: { active: boolean; disabled: boolean }) {
  const routes = useAppStore(s => s.settings.familyRoutes);
  const save = useAppStore(s => s.updateSettings);
  const [saving, setSaving] = useState(false);

  const change = async (id: AppFamily, route: FamilyRoute | "follow") => {
    const next = { ...routes };
    if (route === "follow") delete next[id];
    else next[id] = route;
    setSaving(true);
    try { await save({ familyRoutes: next }, active ? "软件组线路已更新" : "已保存，开启分组后生效"); }
    finally { setSaving(false); }
  };
  return <section className="space-y-2 pt-3 border-t border-hairline">
    <h3 className="text-sm font-semibold">每组软件走哪条线路</h3>
    <p className="text-xs text-ink-secondary">「跟随」沿用直连名单和原上网方式。选「代理」使用上方端口，选「直连」使用本地网络。{!active && "开启分组后生效。"}</p>
    <div className="divide-y divide-hairline">{families.map(({ id, name, members }) =>
      <div key={id} className="flex items-center justify-between flex-wrap gap-2 py-2">
        <div><div className="text-[13px] font-medium">{name}</div><p className="text-[11px] text-ink-secondary">{members}</p></div>
        <div role="group" aria-label={name + "的线路"} className="flex gap-0.5 bg-sidebar rounded-control p-0.5">
          {choices.map(([value, label]) => {
            const selected = (routes?.[id] ?? "follow") === value;
            return <button type="button" key={value} aria-pressed={selected} disabled={saving || disabled}
              className={"px-2.5 py-1 rounded-control text-xs disabled:opacity-50 " + (selected ? "bg-surface text-accent font-semibold shadow-sm" : "text-ink-secondary")}
              onClick={() => { if (!selected) void change(id, value); }}>{label}</button>;
          })}
        </div>
      </div>)}</div>
  </section>;
}
