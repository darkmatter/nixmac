import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import "@testing-library/jest-dom";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { GitHubSource } from "@/components/widget/onboarding/source/github-source";

type AccountStatus = { webApiAuthReady: boolean };
type GithubStart = { installUrl: string; state: string };
type GithubBootstrapStatus = { state: string; connected: boolean };
type GithubStatus = { connected: boolean; login: string | null; installationId: number | null };
type SignInSocialInput = { authClient: unknown; provider: "github" };

const mockAccountStatus = vi.fn<() => Promise<AccountStatus>>();
const mockBootstrapStart = vi.fn<() => Promise<GithubStart>>();
const mockBootstrapStatus = vi.fn<(input: { state: string }) => Promise<GithubBootstrapStatus>>();
const mockConnectStart = vi.fn<() => Promise<GithubStart>>();
const mockGitHubStatus = vi.fn<() => Promise<GithubStatus>>();
const mockListRepos = vi.fn<() => Promise<never[]>>();
const mockOpen = vi.fn<(url: string) => Promise<void>>();
const mockSignInSocial = vi.fn<(input: SignInSocialInput) => Promise<void>>();
const mockAuthClient = vi.hoisted(() => ({}));

vi.mock("@/lib/auth", () => ({
  auth: mockAuthClient,
}));

vi.mock("@/lib/orpc", async () => {
  const { createTanstackQueryUtils } = await import("@orpc/tanstack-query");
  const client = {
    account: {
      status: () => mockAccountStatus(),
    },
    github: {
      bootstrapStart: () => mockBootstrapStart(),
      bootstrapStatus: (input: { state: string }) => mockBootstrapStatus(input),
      connectStart: () => mockConnectStart(),
      status: () => mockGitHubStatus(),
      listRepos: () => mockListRepos(),
      localAuthStatus: async () => ({
        ghInstalled: false,
        ghAuthenticated: false,
        ghLogin: null,
        ghUsesSsh: false,
        sshAuthenticated: false,
        sshLogin: null,
        sshConfigReady: false,
        privateRepos: [],
      }),
      configureNixSsh: async () => ({ ok: true, message: "Configured." }),
      verifyNixPrivateRepo: async (input: { repoRef: string }) => ({
        ok: true,
        repoRef: input.repoRef,
        rev: "abc1234",
        message: `Verified ${input.repoRef}`,
        error: null,
      }),
    },
  };
  return { client, orpc: createTanstackQueryUtils(client) };
});

vi.mock("@daveyplate/better-auth-tauri", () => ({
  signInSocial: (input: SignInSocialInput) => mockSignInSocial(input),
}));

vi.mock("@tauri-apps/plugin-shell", () => ({
  open: (url: string) => mockOpen(url),
}));

function renderGitHubSource() {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return render(
    <QueryClientProvider client={queryClient}>
      <GitHubSource />
    </QueryClientProvider>,
  );
}

describe("GitHubSource", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockAccountStatus.mockResolvedValue({ webApiAuthReady: false });
    mockBootstrapStart.mockResolvedValue({
      installUrl: "https://github.com/apps/nixmac/installations/new?state=state-1",
      state: "state-1",
    });
    mockBootstrapStatus.mockResolvedValue({ state: "pending", connected: false });
    mockConnectStart.mockResolvedValue({
      installUrl: "https://github.com/apps/nixmac/installations/new?state=state-2",
      state: "state-2",
    });
    mockGitHubStatus.mockResolvedValue({ connected: false, login: null, installationId: null });
    mockListRepos.mockResolvedValue([]);
    mockOpen.mockResolvedValue(undefined);
    mockSignInSocial.mockResolvedValue(undefined);
  });

  // The primary button runs the server bootstrap (device code) flow by default;
  // see USE_SERVER_BOOTSTRAP_DEFAULT in github-source.tsx.
  it("starts GitHub auth through the server bootstrap device flow", async () => {
    renderGitHubSource();

    const connectButton = await screen.findByTestId("github-connect-button");
    await act(async () => {
      fireEvent.click(connectButton);
    });

    await waitFor(() => expect(mockBootstrapStart).toHaveBeenCalled());
    expect(mockOpen).toHaveBeenCalledWith(
      "https://github.com/apps/nixmac/installations/new?state=state-1",
    );
    expect(mockSignInSocial).not.toHaveBeenCalled();
  });
});
