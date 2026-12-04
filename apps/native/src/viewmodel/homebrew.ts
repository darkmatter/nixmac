import type { HomebrewInstallDataEvent, HomebrewInstallState } from "@/ipc/types";
import { client } from "@/lib/orpc";
import { uiActions, viewModelActions } from "@nixmac/state";
import { listen } from "@tauri-apps/api/event";
import { bindBackendSlice } from "./_helpers";

const MAX_LOG_LINES = 500;

function mirrorHomebrewInstallState(next: HomebrewInstallState): void {
  const prev = viewModelActions.getState().homebrewInstall;
  const startingRun = next.installing && !prev?.installing;
  viewModelActions.setState(
    startingRun ? { homebrewInstall: next, homebrewLog: [] } : { homebrewInstall: next },
  );
  if (next.lastError && next.lastError !== prev?.lastError) {
    uiActions.setError(next.lastError);
  }
}

export async function startHomebrewInstallSync(): Promise<() => void> {
  const stopState = await bindBackendSlice<HomebrewInstallState>({
    hydrate: () => client.homebrew.installState(),
    event: "homebrew_install_state_changed",
    mirror: mirrorHomebrewInstallState,
  });

  const stopData = await listen<HomebrewInstallDataEvent>("homebrew:install:data", (event) => {
    const chunk = event.payload?.chunk;
    if (!chunk) return;
    const newLines = chunk
      .split(/\r?\n/)
      .map((line) => line.trimEnd())
      .filter((line) => line.length > 0);
    if (newLines.length === 0) return;

    const current = viewModelActions.getState().homebrewLog;
    const combined = [...current, ...newLines];
    viewModelActions.setState({
      homebrewLog: combined.length > MAX_LOG_LINES ? combined.slice(-MAX_LOG_LINES) : combined,
    });
  });

  return () => {
    stopData();
    stopState();
  };
}
