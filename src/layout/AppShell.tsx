import { CircleHelp } from "lucide-react";
import type { ComponentType } from "react";
import type { NavTab } from "../types";
import { pages } from "./navigation";
import { ForceTakeoverCard } from "../components/ForceTakeoverCard";
import { DirectWhitelistCard } from "../components/DirectWhitelistCard";
import { RecoveryPage } from "../pages/RecoveryPage";
import { SubscriptionsPage } from "../pages/SubscriptionsPage";
import { CrashRecoveryBanner } from "../components/CrashRecoveryBanner";
import { SubscriptionModal } from "../components/SubscriptionModal";
import { ToastHost } from "../components/ToastHost";
import { DevicesPage } from "../pages/DevicesPage";
import { BackgroundAppsPage } from "../pages/BackgroundAppsPage";
import { HomePage } from "../pages/HomePage";
import { NetworkAuditPage } from "../pages/NetworkAuditPage";
import { SettingsPage } from "../pages/SettingsPage";
import { useAppStore } from "../stores/useAppStore";
import { LeftSidebar } from "./LeftSidebar";
import { RightInspector } from "./RightInspector";
import { TopToolbar } from "./TopToolbar";

const views: Record<NavTab, ComponentType> = {
  home: HomePage, processes: BackgroundAppsPage, devices: DevicesPage, proxy: ForceTakeoverCard, subscriptions: SubscriptionsPage,
  bypass: DirectWhitelistCard, audit: NetworkAuditPage, recovery: RecoveryPage, settings: SettingsPage,
};

export function AppShell() {
  const navTab = useAppStore((s) => s.navTab);

  const page = pages[navTab];
  const View = views[navTab];
  return (
    <div className="h-screen w-screen flex flex-col bg-canvas text-ink overflow-hidden">
      <TopToolbar />

      <div className="flex-1 flex min-h-0">
        <LeftSidebar />

        <main key={navTab} className="flex-1 min-w-0 overflow-y-auto bg-canvas">
          <div className="page-content">
            <CrashRecoveryBanner />
            {navTab !== "home" && (
              <header className="page-heading">
                <div><h1>{page.title}</h1><p>{page.description}</p></div>
                <details className="page-help"><summary><CircleHelp size={15} />功能说明</summary>
                  <p>{page.help}</p>
                </details>
              </header>
            )}
            <View />
          </div>
        </main>

        <RightInspector />
      </div>

      <SubscriptionModal />
      <ToastHost />
    </div>
  );
}
