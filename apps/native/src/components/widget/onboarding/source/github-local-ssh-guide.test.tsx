import type {
  ConfigureNixSshResult,
  GithubLocalAuthStatus,
  GithubRepo,
  NixPrivateRepoVerifyResult,
} from "@/ipc/types";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import "@testing-library/jest-dom";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

const mockLocalAuthStatus = vi.fn<() => Promise<GithubLocalAuthStatus>>();
const mockConfigureNixSsh = vi.fn<() => Promise<ConfigureNixSshResult>>();
const mockVerifyNixPrivateRepo = vi.fn<
  (input: { repoRef: string }) => Promise<NixPrivateRepoVerifyResult>
>();

vi.mock("@/lib/orpc", async () => {
  const { createTanstackQueryUtils } = await import("@orpc/tanstack-query");
  const client = {
    github: {
      localAuthStatus: () => mockLocalAuthStatus(),
      configureNixSsh: () => mockConfigureNixSsh(),
      verifyNixPrivateRepo: (input: { repoRef: string }) => mockVerifyNixPrivateRepo(input),
    },
  };
  return { client, orpc: createTanstackQueryUtils(client) };
});

import { GitHubLocalSshGuide } from "./github-local-ssh-guide";

function renderGuide(repos: GithubRepo[] = []) {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return render(
    <QueryClientProvider client={queryClient}>
      <GitHubLocalSshGuide repos={repos} />
    </QueryClientProvider>,
  );
}

describe("GitHubLocalSshGuide", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockLocalAuthStatus.mockResolvedValue({
      ghInstalled: false,
      ghAuthenticated: false,
      ghLogin: null,
      ghUsesSsh: false,
      sshAuthenticated: false,
      sshLogin: null,
      sshConfigReady: false,
      privateRepos: [],
    });
    mockConfigureNixSsh.mockResolvedValue({
      ok: true,
      message: "Added a github.com entry to ~/.ssh/config and configured GitHub CLI for SSH.",
    });
    mockVerifyNixPrivateRepo.mockResolvedValue({
      ok: true,
      repoRef: "octocat/private-darwin",
      rev: "0123456789abcdef0123456789abcdef01234567",
      message: "Verified: Nix fetched octocat/private-darwin over SSH (commit 0123456).",
      error: null,
    });
  });

  it("guides gh CLI SSH login and configures Nix SSH", async () => {
    renderGuide();

    expect(
      await screen.findByText(/brew install gh && gh auth login --hostname github.com --git-protocol ssh --web/),
    ).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Configure Nix SSH" }));
    await waitFor(() => {
      expect(mockConfigureNixSsh).toHaveBeenCalledTimes(1);
    });
    expect(
      await screen.findByText(/Added a github.com entry to ~\/\.ssh\/config/),
    ).toBeInTheDocument();
  });

  it("pre-selects a private flake repo and verifies Nix SSH access against it", async () => {
    mockLocalAuthStatus.mockResolvedValue({
      ghInstalled: true,
      ghAuthenticated: true,
      ghLogin: "octocat",
      ghUsesSsh: true,
      sshAuthenticated: true,
      sshLogin: "octocat",
      sshConfigReady: true,
      privateRepos: ["octocat/other-private"],
    });

    renderGuide([
      {
        owner: "octocat",
        name: "public-site",
        private: false,
        updatedAt: "2026-01-01T00:00:00Z",
        defaultBranch: "main",
        hasFlake: true,
      },
      {
        owner: "octocat",
        name: "private-darwin",
        private: true,
        updatedAt: "2026-01-02T00:00:00Z",
        defaultBranch: "main",
        hasFlake: true,
      },
    ]);

    const select = (await screen.findByLabelText("Private repository to verify")) as HTMLSelectElement;
    expect(select.value).toBe("octocat/private-darwin");

    fireEvent.click(screen.getByRole("button", { name: "Verify with Nix" }));

    await waitFor(() => {
      expect(mockVerifyNixPrivateRepo).toHaveBeenCalledWith({
        repoRef: "octocat/private-darwin",
      });
    });
    expect(
      await screen.findByText(/Verified: Nix fetched octocat\/private-darwin over SSH/),
    ).toBeInTheDocument();
    expect(screen.getByText("GitHub CLI & Nix SSH access verified")).toBeInTheDocument();
  });
});
