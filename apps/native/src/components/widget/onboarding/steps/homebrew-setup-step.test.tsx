import type { HomebrewInstallState } from "@/ipc/types";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

const mockCheckHomebrew = vi.fn<() => Promise<void>>();
const mockInstallHomebrew = vi.fn<() => Promise<void>>();
const mockSetHomebrewSkipped = vi.fn<(skipped: boolean) => void>();

let mockHomebrewInstall: HomebrewInstallState | null = null;
let mockHomebrewLog: string[] = [];

vi.mock("@/hooks/use-homebrew-install", () => ({
  useHomebrewInstall: () => ({
    checkHomebrew: mockCheckHomebrew,
    installHomebrew: mockInstallHomebrew,
  }),
}));

vi.mock("@nixmac/state", () => ({
  useViewModel: (
    selector: (state: { homebrewInstall: HomebrewInstallState | null; homebrewLog: string[] }) => unknown,
  ) => selector({ homebrewInstall: mockHomebrewInstall, homebrewLog: mockHomebrewLog }),
  onboardingActions: {
    setHomebrewSkipped: (skipped: boolean) => mockSetHomebrewSkipped(skipped),
  },
}));

import { HomebrewSetupStep } from "./homebrew-setup-step";

describe("HomebrewSetupStep", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockHomebrewInstall = null;
    mockHomebrewLog = [];
    mockCheckHomebrew.mockResolvedValue(undefined);
    mockInstallHomebrew.mockResolvedValue(undefined);
  });

  it("checks Homebrew automatically when status has not been probed yet", async () => {
    render(<HomebrewSetupStep />);

    expect(screen.getByText(/Checking for Homebrew/i)).toBeTruthy();
    await waitFor(() => {
      expect(mockCheckHomebrew).toHaveBeenCalledTimes(1);
    });
  });

  it("offers Install Homebrew, Check again, and Skip when missing", async () => {
    mockHomebrewInstall = {
      installed: false,
      installing: false,
      installPhase: null,
      lastError: null,
    };

    render(<HomebrewSetupStep />);

    fireEvent.click(screen.getByRole("button", { name: /Install Homebrew/i }));
    await waitFor(() => {
      expect(mockInstallHomebrew).toHaveBeenCalledTimes(1);
    });

    fireEvent.click(screen.getByRole("button", { name: /Skip for now/i }));
    expect(mockSetHomebrewSkipped).toHaveBeenCalledWith(true);
  });

  it("shows live phase label and streamed log lines while installing", () => {
    mockHomebrewInstall = {
      installed: false,
      installing: true,
      installPhase: "command-line-tools",
      lastError: null,
    };
    mockHomebrewLog = ["==> Command Line Tools are required", "==> Waiting…"];

    render(<HomebrewSetupStep />);

    expect(screen.getByText(/Waiting for macOS Command Line Tools/i)).toBeTruthy();
    expect(screen.getByText("==> Command Line Tools are required")).toBeTruthy();
    expect(screen.getByRole("button", { name: /Skip for now/i })).toBeTruthy();
  });

  it("surfaces failure detail with Try again button", () => {
    mockHomebrewInstall = {
      installed: false,
      installing: false,
      installPhase: null,
      lastError: "Administrator authorization was cancelled.",
    };

    render(<HomebrewSetupStep />);

    expect(screen.getByText("Administrator authorization was cancelled.")).toBeTruthy();
    expect(screen.getByRole("button", { name: /Try again/i })).toBeTruthy();
  });

  it("renders installed confirmation when Homebrew is present", () => {
    mockHomebrewInstall = {
      installed: true,
      installing: false,
      installPhase: null,
      lastError: null,
    };
    render(<HomebrewSetupStep />);

    expect(screen.getByText(/Homebrew is installed/i)).toBeTruthy();
  });

  it("surfaces a retryable error with Skip if the initial Homebrew probe fails", async () => {
    mockCheckHomebrew.mockRejectedValueOnce(new Error("brew probe failed"));

    render(<HomebrewSetupStep />);

    await waitFor(() => {
      expect(screen.getByText("brew probe failed")).toBeTruthy();
    });
    expect(screen.getByRole("button", { name: /Check again/i })).toBeTruthy();
    expect(screen.getByRole("button", { name: /Skip for now/i })).toBeTruthy();
  });
});
