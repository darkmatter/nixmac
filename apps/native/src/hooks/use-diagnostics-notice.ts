import { tauriAPI } from "@/ipc/api";
import { useViewModel } from "@nixmac/state";
import { useEffect, useRef } from "react";
import { toast } from "sonner";

/**
 * One-time disclosure that anonymous diagnostics are enabled by default.
 *
 * Shown once per install (gated on `diagnosticsNoticeAcknowledged`). The
 * acknowledgement is only persisted once the toast leaves the screen
 * (dismissed, auto-closed, or acted on) — if the app quits while the notice
 * is still up, it re-appears on the next launch instead of being silently
 * marked as seen.
 */
export function useDiagnosticsNotice(): void {
  // Ref guard: StrictMode double-invokes effects in dev, and the ack write
  // round-trips through the backend before the viewmodel mirror updates.
  const shown = useRef(false);

  const hydrated = useViewModel((s) => s.preferences !== null && s.preferences !== undefined);
  const acknowledged = useViewModel(
    (s) => s.preferences?.diagnosticsNoticeAcknowledged ?? true,
  );

  useEffect(() => {
    if (!hydrated || acknowledged || shown.current) return;
    shown.current = true;

    let didAcknowledge = false;
    const acknowledge = () => {
      if (didAcknowledge) return;
      didAcknowledge = true;
      void tauriAPI.ui.setPrefs({ diagnosticsNoticeAcknowledged: true });
    };

    const toastId = toast.info("Anonymous diagnostics are enabled", {
      description:
        "It would help us a lot if you kept this enabled. No file contents or personal data are ever sent. However, you can turn this off anytime in Settings → General.",
      duration: 30000,
      // sonner fires onDismiss for manual close and onAutoClose for duration
      // expiry; an action click closes the toast without firing either, so the
      // button also calls acknowledge() directly.
      onDismiss: acknowledge,
      onAutoClose: acknowledge,
      action: {
        label: "Dismiss",
        onClick: () => {
          acknowledge();
          toast.dismiss(toastId);
        },
      },
    });
  }, [hydrated, acknowledged]);
}
