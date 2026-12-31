import { renderHook } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

const mockSetPrefs = vi.fn<(...args: unknown[]) => Promise<{ ok: boolean }>>();
const mockSetEnabled = vi.fn<(...args: unknown[]) => void>();
const mockToastInfo = vi.fn<(...args: unknown[]) => string>();
const mockToastDismiss = vi.fn<(...args: unknown[]) => void>();

let mockPreferences: { diagnosticsNoticeAcknowledged?: boolean } | null | undefined = null;

vi.mock("@/ipc/api", () => ({
  tauriAPI: {
    ui: {
      setPrefs: (...args: unknown[]) => mockSetPrefs(...args),
    },
  },
}));

vi.mock("@/lib/telemetry/instance", () => ({
  getTelemetry: () => ({
    setEnabled: (...args: unknown[]) => mockSetEnabled(...args),
  }),
}));

vi.mock("@nixmac/state", () => ({
  useViewModel: (selector: (state: { preferences: typeof mockPreferences }) => unknown) =>
    selector({ preferences: mockPreferences }),
}));

vi.mock("sonner", () => ({
  toast: {
    info: (...args: unknown[]) => mockToastInfo(...args),
    dismiss: (...args: unknown[]) => mockToastDismiss(...args),
  },
}));

import { useDiagnosticsNotice } from "./use-diagnostics-notice";

describe("useDiagnosticsNotice", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockPreferences = { diagnosticsNoticeAcknowledged: false };
    mockToastInfo.mockReturnValue("diagnostics-toast-id");
    mockSetPrefs.mockResolvedValue({ ok: true });
  });

  it("dismisses and acknowledges the notice without disabling telemetry when the button is clicked", () => {
    renderHook(() => useDiagnosticsNotice());

    expect(mockToastInfo).toHaveBeenCalledTimes(1);
    const [title, options] = mockToastInfo.mock.calls[0] as [
      string,
      {
        action?: { label: string; onClick: () => void };
        onDismiss?: () => void;
        onAutoClose?: () => void;
      },
    ];

    expect(title).toBe("Anonymous diagnostics are enabled");
    expect(options.action?.label).toBe("Dismiss");

    options.action?.onClick();

    expect(mockToastDismiss).toHaveBeenCalledWith("diagnostics-toast-id");
    expect(mockSetPrefs).toHaveBeenCalledTimes(1);
    expect(mockSetPrefs).toHaveBeenCalledWith({ diagnosticsNoticeAcknowledged: true });
    expect(mockSetEnabled).not.toHaveBeenCalled();

    // Subsequent onDismiss callback from sonner must not double-write prefs.
    options.onDismiss?.();
    expect(mockSetPrefs).toHaveBeenCalledTimes(1);
  });

  it("does not show the notice once acknowledged", () => {
    mockPreferences = { diagnosticsNoticeAcknowledged: true };

    renderHook(() => useDiagnosticsNotice());

    expect(mockToastInfo).not.toHaveBeenCalled();
  });
});
