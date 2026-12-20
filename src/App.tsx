import { AppShell } from "./components/AppShell";
import { LauncherProvider, useLauncher } from "./context/LauncherContext";
import { BackupsPage } from "./pages/BackupsPage";
import { BridgePage } from "./pages/BridgePage";
import { ConfigPage } from "./pages/ConfigPage";
import { ConsolePage } from "./pages/ConsolePage";
import { DashboardPage } from "./pages/DashboardPage";
import { DiagnosticsPage } from "./pages/DiagnosticsPage";
import { SettingsPage } from "./pages/SettingsPage";
import { UpdatesPage } from "./pages/UpdatesPage";

function ActiveView() {
  const { activeTab } = useLauncher();

  switch (activeTab) {
    case "dashboard":
      return <DashboardPage />;
    case "bridge":
      return <BridgePage />;
    case "console":
      return <ConsolePage />;
    case "updates":
      return <UpdatesPage />;
    case "config":
      return <ConfigPage />;
    case "backups":
      return <BackupsPage />;
    case "diagnostics":
      return <DiagnosticsPage />;
    case "settings":
      return <SettingsPage />;
  }
}

export function App() {
  return (
    <LauncherProvider>
      <AppShell>
        <ActiveView />
      </AppShell>
    </LauncherProvider>
  );
}

export default App;
