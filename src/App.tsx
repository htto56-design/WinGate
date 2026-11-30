import { useEffect } from "react";

import { AppShell } from "./layout/AppShell";
import { useAppStore } from "./stores/useAppStore";

export default function App() {
  const initApp = useAppStore((s) => s.initApp);

  useEffect(() => {
    const controller = new AbortController();
    void initApp(controller.signal);
    return () => controller.abort();
  }, [initApp]);

  return <AppShell />;
}
