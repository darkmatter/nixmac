import type { BuildFailureDiagnosis } from "@/ipc/types";
import "@testing-library/jest-dom";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

const mockDiagnoseBuildFailure = vi.fn<
  (input: {
    errorMessage: string | null;
    errorType: string | null;
    logLines: string[];
  }) => Promise<BuildFailureDiagnosis>
>();

vi.mock("@/lib/orpc", () => ({
  client: {
    darwin: {
      diagnoseBuildFailure: (input: {
        errorMessage: string | null;
        errorType: string | null;
        logLines: string[];
      }) => mockDiagnoseBuildFailure(input),
    },
  },
}));

import { BuildFailureHelp } from "./build-failure-help";

describe("BuildFailureHelp", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockDiagnoseBuildFailure.mockResolvedValue({
      summary: "The package `ripgrep-typo` is not defined in nixpkgs.",
      likelyCause: "undefined variable 'ripgrep-typo' in packages.nix:12",
      steps: [
        {
          title: "Rename ripgrep-typo to ripgrep",
          detail: "Open packages.nix line 12 and change ripgrep-typo to ripgrep.",
          command: "nix flake check",
        },
      ],
      canAutoFix: true,
    });
  });

  it("calls the LLM on failure and renders concrete diagnosis steps and Fix with AI", async () => {
    const onFixWithAi = vi.fn<() => void>();

    render(
      <BuildFailureHelp
        errorMessage="error: undefined variable 'ripgrep-typo'"
        errorType="evaluation_error"
        rawLines={["evaluating flake...", "error: undefined variable 'ripgrep-typo'"]}
        hasInference
        canFixWithAi
        onFixWithAi={onFixWithAi}
      />,
    );

    expect(await screen.findByText(/The package `ripgrep-typo` is not defined/)).toBeInTheDocument();
    expect(screen.getByText("Rename ripgrep-typo to ripgrep")).toBeInTheDocument();
    expect(screen.getByText("nix flake check")).toBeInTheDocument();
    expect(mockDiagnoseBuildFailure).toHaveBeenCalledWith({
      errorMessage: "error: undefined variable 'ripgrep-typo'",
      errorType: "evaluation_error",
      logLines: ["evaluating flake...", "error: undefined variable 'ripgrep-typo'"],
    });

    fireEvent.click(screen.getByRole("button", { name: /Fix with AI/i }));
    expect(onFixWithAi).toHaveBeenCalledTimes(1);
  });

  it("prompts to configure AI inference when no provider is configured", () => {
    render(
      <BuildFailureHelp
        errorMessage="build failed"
        errorType="build_error"
        rawLines={["error: build failed"]}
        hasInference={false}
      />,
    );

    expect(screen.getByText(/Configure an AI provider/i)).toBeInTheDocument();
    expect(mockDiagnoseBuildFailure).not.toHaveBeenCalled();
  });

  it("offers retry when the LLM diagnosis request fails", async () => {
    mockDiagnoseBuildFailure.mockRejectedValueOnce(new Error("API timeout"));

    render(
      <BuildFailureHelp
        errorMessage="build failed"
        errorType="build_error"
        rawLines={["error: build failed"]}
        hasInference
      />,
    );

    expect(await screen.findByText(/API timeout/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Retry AI help" }));

    await waitFor(() => {
      expect(mockDiagnoseBuildFailure).toHaveBeenCalledTimes(2);
    });
    expect(await screen.findByText(/The package `ripgrep-typo`/)).toBeInTheDocument();
  });
});
