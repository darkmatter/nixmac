"use client";

import { Button } from "@/components/ui/button";
import type { GithubRepo, NixPrivateRepoVerifyResult } from "@/ipc/types";
import { client, orpc } from "@/lib/orpc";
import { cn } from "@/lib/utils";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  Check,
  ChevronDown,
  ChevronUp,
  CircleAlert,
  Copy,
  KeyRound,
  Loader2,
  Lock,
  RefreshCw,
  ShieldCheck,
  Terminal,
  Wrench,
} from "lucide-react";
import { useEffect, useMemo, useState } from "react";

interface GitHubLocalSshGuideProps {
  /** Repositories fetched via the GitHub App connection (used to pre-fill a private repo for Nix verification). */
  repos: GithubRepo[];
}

const GH_INSTALL_AND_LOGIN_CMD =
  "brew install gh && gh auth login --hostname github.com --git-protocol ssh --web";
const GH_LOGIN_SSH_CMD =
  "gh auth login --hostname github.com --git-protocol ssh --web";
const SSH_KEYCHAIN_CMD =
  "ssh-add --apple-use-keychain ~/.ssh/id_ed25519 && ssh -T git@github.com";

function StepBadge({ ok, loading }: { ok: boolean; loading?: boolean }) {
  return (
    <span
      className={cn(
        "mt-0.5 flex size-6 shrink-0 items-center justify-center rounded-full",
        ok
          ? "bg-success/15 text-success"
          : "bg-muted text-muted-foreground",
      )}
      aria-hidden="true"
    >
      {loading ? (
        <Loader2 className="size-3.5 animate-spin" />
      ) : ok ? (
        <Check className="size-3.5" />
      ) : (
        <CircleAlert className="size-3.5" />
      )}
    </span>
  );
}

function CopyableCommand({ command }: { command: string }) {
  const [copied, setCopied] = useState(false);

  async function handleCopy() {
    try {
      await navigator.clipboard.writeText(command);
      setCopied(true);
      setTimeout(() => setCopied(false), 2000);
    } catch {
      // Clipboard may be unavailable; command remains selectable in code block.
    }
  }

  return (
    <div className="mt-2 flex items-center gap-2 rounded-md border border-border bg-background px-2.5 py-1.5">
      <code className="min-w-0 flex-1 overflow-x-auto whitespace-nowrap font-mono text-[11px] text-foreground">
        {command}
      </code>
      <Button
        type="button"
        variant="ghost"
        size="icon"
        className="size-6 shrink-0"
        onClick={handleCopy}
        aria-label={copied ? "Command copied" : "Copy command"}
      >
        {copied ? (
          <Check className="size-3.5 text-success" aria-hidden="true" />
        ) : (
          <Copy className="size-3.5" aria-hidden="true" />
        )}
      </Button>
    </div>
  );
}

/**
 * Guides the user through authenticating their local `gh` CLI and SSH for Nix,
 * then verifies end-to-end private repository access by having `nix` fetch one
 * of their private repos over SSH.
 */
export function GitHubLocalSshGuide({ repos }: GitHubLocalSshGuideProps) {
  const queryClient = useQueryClient();
  const [collapsed, setCollapsed] = useState(false);
  const [selectedRepo, setSelectedRepo] = useState("");
  const [verifyResult, setVerifyResult] = useState<NixPrivateRepoVerifyResult | null>(null);
  const [configureNotice, setConfigureNotice] = useState<string | null>(null);

  const statusQuery = useQuery(orpc.github.localAuthStatus.queryOptions());
  const status = statusQuery.data;

  // Combine private repos discovered via GitHub App and local `gh`, preferring
  // private repos that contain a `flake.nix`.
  const privateRepoCandidates = useMemo(() => {
    const ordered: string[] = [];
    const seen = new Set<string>();
    const add = (ref: string) => {
      const normalized = ref.trim();
      if (!normalized || seen.has(normalized)) return;
      seen.add(normalized);
      ordered.push(normalized);
    };
    for (const repo of repos.filter((r) => r.private && r.hasFlake)) {
      add(`${repo.owner}/${repo.name}`);
    }
    for (const repo of repos.filter((r) => r.private && !r.hasFlake)) {
      add(`${repo.owner}/${repo.name}`);
    }
    for (const ref of status?.privateRepos ?? []) {
      add(ref);
    }
    return ordered;
  }, [repos, status?.privateRepos]);

  useEffect(() => {
    if (!selectedRepo && privateRepoCandidates.length > 0) {
      setSelectedRepo(privateRepoCandidates[0]);
    }
  }, [selectedRepo, privateRepoCandidates]);

  const configureMutation = useMutation({
    mutationFn: () => client.github.configureNixSsh(),
    onSuccess: async (res) => {
      setConfigureNotice(res.message);
      await queryClient.invalidateQueries({
        queryKey: orpc.github.localAuthStatus.key(),
      });
    },
    onError: (err) => {
      setConfigureNotice(err instanceof Error ? err.message : String(err));
    },
  });

  const verifyMutation = useMutation({
    mutationFn: (repoRef: string) => client.github.verifyNixPrivateRepo({ repoRef }),
    onSuccess: (res) => {
      setVerifyResult(res);
    },
    onError: (err) => {
      setVerifyResult({
        ok: false,
        repoRef: selectedRepo,
        rev: null,
        message: err instanceof Error ? err.message : String(err),
        error: null,
      });
    },
  });

  const ghReady = Boolean(status?.ghInstalled && status?.ghAuthenticated && status?.ghUsesSsh);
  const sshReady = Boolean(status?.sshAuthenticated && status?.sshConfigReady);
  const nixVerified = Boolean(verifyResult?.ok);
  const allReady = ghReady && sshReady && nixVerified;

  return (
    <div
      className={cn(
        "rounded-xl border p-4",
        allReady
          ? "border-success/30 bg-success/5"
          : "border-border bg-card",
      )}
      data-testid="github-local-ssh-guide"
    >
      <div className="flex items-start justify-between gap-3">
        <div className="flex items-start gap-2.5">
          <span
            className={cn(
              "mt-0.5 flex size-7 shrink-0 items-center justify-center rounded-lg",
              allReady
                ? "bg-success/15 text-success"
                : "bg-primary/15 text-primary",
            )}
            aria-hidden="true"
          >
            {allReady ? <ShieldCheck className="size-4" /> : <KeyRound className="size-4" />}
          </span>
          <div>
            <p className="font-semibold text-sm">
              {allReady
                ? "GitHub CLI & Nix SSH access verified"
                : "Set up local GitHub CLI & Nix SSH access"}
            </p>
            <p className="text-muted-foreground text-xs leading-relaxed">
              {allReady
                ? `Nix can fetch private GitHub repositories over SSH (${verifyResult?.repoRef}).`
                : "Authenticate your local gh CLI and SSH key so Nix can fetch private repositories and flake inputs during builds."}
            </p>
          </div>
        </div>

        <div className="flex shrink-0 items-center gap-1">
          <Button
            type="button"
            variant="ghost"
            size="sm"
            onClick={() => void statusQuery.refetch()}
            disabled={statusQuery.isFetching}
            aria-label="Re-check local GitHub SSH setup"
          >
            <RefreshCw
              className={cn("size-3.5", statusQuery.isFetching && "animate-spin")}
              aria-hidden="true"
            />
            Re-check
          </Button>
          <Button
            type="button"
            variant="ghost"
            size="icon"
            className="size-7"
            onClick={() => setCollapsed((v) => !v)}
            aria-label={collapsed ? "Expand SSH guide" : "Collapse SSH guide"}
          >
            {collapsed ? (
              <ChevronDown className="size-4" aria-hidden="true" />
            ) : (
              <ChevronUp className="size-4" aria-hidden="true" />
            )}
          </Button>
        </div>
      </div>

      {!collapsed ? (
        <ol className="mt-4 flex flex-col gap-3">
          {/* Step 1: GitHub CLI authenticated with SSH */}
          <li className="flex gap-3 rounded-lg border border-border bg-background/60 p-3">
            <StepBadge ok={ghReady} loading={statusQuery.isLoading} />
            <div className="min-w-0 flex-1">
              <div className="flex items-center gap-2">
                <Terminal className="size-3.5 text-muted-foreground" aria-hidden="true" />
                <p className="font-medium text-xs">
                  1. Authenticate local GitHub CLI (<code className="font-mono">gh</code>) over SSH
                </p>
              </div>
              {ghReady ? (
                <p className="mt-1 text-muted-foreground text-xs">
                  Authenticated{status?.ghLogin ? <> as <span className="font-medium">@{status.ghLogin}</span></> : null} using SSH.
                </p>
              ) : (
                <>
                  <p className="mt-1 text-muted-foreground text-xs leading-relaxed">
                    {!status?.ghInstalled
                      ? "Install the GitHub CLI and sign in with SSH (this also generates or uploads an SSH key to GitHub):"
                      : !status.ghAuthenticated
                        ? "Run this in Terminal to sign in to GitHub CLI using SSH:"
                        : "GitHub CLI is signed in with HTTPS. Switch it to SSH or run:"}
                  </p>
                  <CopyableCommand
                    command={
                      status?.ghInstalled ? GH_LOGIN_SSH_CMD : GH_INSTALL_AND_LOGIN_CMD
                    }
                  />
                </>
              )}
            </div>
          </li>

          {/* Step 2: SSH agent + ~/.ssh/config for Nix */}
          <li className="flex gap-3 rounded-lg border border-border bg-background/60 p-3">
            <StepBadge ok={sshReady} loading={statusQuery.isLoading} />
            <div className="min-w-0 flex-1">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex items-center gap-2">
                  <Wrench className="size-3.5 text-muted-foreground" aria-hidden="true" />
                  <p className="font-medium text-xs">
                    2. Enable non-interactive SSH for Nix
                  </p>
                </div>
                {!sshReady ? (
                  <Button
                    type="button"
                    size="sm"
                    variant="secondary"
                    className="h-7 px-2.5 text-xs"
                    disabled={configureMutation.isPending}
                    onClick={() => configureMutation.mutate()}
                  >
                    {configureMutation.isPending ? (
                      <>
                        <Loader2 className="size-3 animate-spin" aria-hidden="true" />
                        Configuring…
                      </>
                    ) : (
                      "Configure Nix SSH"
                    )}
                  </Button>
                ) : null}
              </div>
              {sshReady ? (
                <p className="mt-1 text-muted-foreground text-xs">
                  SSH authentication to <code className="font-mono">git@github.com</code> succeeded
                  {status?.sshLogin ? <> as <span className="font-medium">@{status.sshLogin}</span></> : null} and <code className="font-mono">~/.ssh/config</code> is ready for Nix.
                </p>
              ) : (
                <>
                  <p className="mt-1 text-muted-foreground text-xs leading-relaxed">
                    Nix fetches private inputs without a terminal prompt. Click{" "}
                    <span className="font-medium text-foreground">Configure Nix SSH</span> to add{" "}
                    <code className="font-mono">Host github.com</code> with macOS Keychain to{" "}
                    <code className="font-mono">~/.ssh/config</code>, or add your key manually:
                  </p>
                  <CopyableCommand command={SSH_KEYCHAIN_CMD} />
                </>
              )}
              {configureNotice ? (
                <p className="mt-2 text-primary text-xs">{configureNotice}</p>
              ) : null}
            </div>
          </li>

          {/* Step 3: Verify Nix can fetch a private repo via SSH */}
          <li className="flex gap-3 rounded-lg border border-border bg-background/60 p-3">
            <StepBadge ok={nixVerified} loading={verifyMutation.isPending} />
            <div className="min-w-0 flex-1">
              <div className="flex items-center gap-2">
                <Lock className="size-3.5 text-muted-foreground" aria-hidden="true" />
                <p className="font-medium text-xs">
                  3. Verify Nix can access your private repos
                </p>
              </div>
              <p className="mt-1 text-muted-foreground text-xs leading-relaxed">
                Test that Nix itself can fetch a private GitHub repository over SSH before building.
              </p>

              <div className="mt-2 flex flex-col gap-2 sm:flex-row">
                {privateRepoCandidates.length > 0 ? (
                  <select
                    aria-label="Private repository to verify"
                    value={selectedRepo}
                    onChange={(e) => {
                      setSelectedRepo(e.target.value);
                      setVerifyResult(null);
                    }}
                    className="min-w-0 flex-1 rounded-md border border-input bg-background px-2.5 py-1.5 font-mono text-xs outline-none focus-visible:ring-2 focus-visible:ring-ring"
                  >
                    {privateRepoCandidates.map((ref) => (
                      <option key={ref} value={ref}>
                        {ref}
                      </option>
                    ))}
                  </select>
                ) : (
                  <input
                    type="text"
                    aria-label="Private repository to verify"
                    value={selectedRepo}
                    onChange={(e) => {
                      setSelectedRepo(e.target.value);
                      setVerifyResult(null);
                    }}
                    placeholder="owner/private-repo"
                    className="min-w-0 flex-1 rounded-md border border-input bg-background px-2.5 py-1.5 font-mono text-xs outline-none focus-visible:ring-2 focus-visible:ring-ring"
                  />
                )}
                <Button
                  type="button"
                  size="sm"
                  className="shrink-0"
                  disabled={!selectedRepo.trim() || verifyMutation.isPending}
                  onClick={() => verifyMutation.mutate(selectedRepo.trim())}
                >
                  {verifyMutation.isPending ? (
                    <>
                      <Loader2 className="size-3.5 animate-spin" aria-hidden="true" />
                      Verifying…
                    </>
                  ) : (
                    "Verify with Nix"
                  )}
                </Button>
              </div>

              {verifyResult ? (
                <div
                  className={cn(
                    "mt-2 rounded-md border px-2.5 py-2 text-xs",
                    verifyResult.ok
                      ? "border-success/30 bg-success/10 text-success"
                      : "border-destructive/30 bg-destructive/10 text-destructive",
                  )}
                  role="status"
                >
                  <p>{verifyResult.message}</p>
                  {verifyResult.error ? (
                    <pre className="mt-1.5 max-h-24 overflow-auto whitespace-pre-wrap break-all font-mono text-[11px] opacity-85">
                      {verifyResult.error}
                    </pre>
                  ) : null}
                </div>
              ) : null}
            </div>
          </li>
        </ol>
      ) : null}
    </div>
  );
}
