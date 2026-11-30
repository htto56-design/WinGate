import { Monitor } from "lucide-react";
import { useAppStore } from "../stores/useAppStore";
import type { NavTab } from "../types";
import { pages } from "./navigation";

const tabs = Object.keys(pages) as NavTab[];
const groups = [...new Set(tabs.map((tab) => pages[tab].group))];

export function LeftSidebar() {
  const active = useAppStore((s) => s.navTab);
  const navigate = useAppStore((s) => s.setNavTab);
  const adapter = useAppStore((s) => s.telemetry.activeAdapterName);

  return (
    <aside className="app-rail">
      <nav aria-label="主导航">
        {groups.map((group) => (
          <div className="rail-group" key={group}>
            <p>{group}</p>
            {tabs.filter((tab) => pages[tab].group === group).map((tab) => {
              const { icon: Icon, title } = pages[tab];
              return <button key={tab} type="button" aria-current={active === tab ? "page" : undefined}
                onClick={() => navigate(tab)}><Icon size={17} strokeWidth={1.7} />{title}</button>;
            })}
          </div>
        ))}
      </nav>
      <div className="rail-device"><Monitor size={18} /><div><strong>这台电脑</strong><small>{adapter || "等待网卡信息"}</small></div></div>
    </aside>
  );
}
