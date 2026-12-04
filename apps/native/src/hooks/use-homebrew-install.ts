import { client } from "@/lib/orpc";
import { useCallback } from "react";

export function useHomebrewInstall() {
  const checkHomebrew = useCallback(async () => {
    await client.homebrew.checkInstall();
  }, []);
  const installHomebrew = useCallback(async () => {
    await client.homebrew.installStart();
  }, []);

  return { checkHomebrew, installHomebrew };
}
